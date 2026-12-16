//! `cleandrive mcp`: the commands as tools of a Model Context Protocol
//! server. Requests go in on stdin, one JSON message per line; every reply
//! is read back from stdout and checked.

mod support;

use std::io::{BufRead, BufReader, Write};
use std::process::{Child, ChildStdin, Command, Stdio};
use std::sync::mpsc::{self, Receiver};
use std::thread;
use std::time::Duration;

use support::{Fixture, Value, parse_json};

/// A running server and the lines it writes.
struct Session {
    child: Child,
    input: Option<ChildStdin>,
    lines: Receiver<String>,
}

impl Session {
    fn start() -> Self {
        Session::start_with(&[])
    }

    /// Starts the server with more arguments after `mcp`.
    fn start_with(arguments: &[&str]) -> Self {
        Session::start_with_environment(arguments, &[])
    }

    /// Starts the server with more arguments and environment variables.
    fn start_with_environment(
        arguments: &[&str],
        environment: &[(&str, &std::path::Path)],
    ) -> Self {
        let mut child = Command::new(env!("CARGO_BIN_EXE_cleandrive"))
            .arg("mcp")
            .args(arguments)
            .env("CLEANDRIVE_USER_POLICY", "")
            .envs(environment.iter().map(|(name, value)| (*name, *value)))
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .expect("the server should start");
        let input = child.stdin.take();
        let output = BufReader::new(child.stdout.take().expect("a stdout pipe"));
        let (sender, lines) = mpsc::channel();
        thread::spawn(move || {
            for line in output.lines().map_while(Result::ok) {
                if sender.send(line).is_err() {
                    break;
                }
            }
        });
        Session {
            child,
            input,
            lines,
        }
    }

    fn send(&mut self, message: &str) {
        let input = self.input.as_mut().expect("stdin is still open");
        writeln!(input, "{message}").expect("the server should accept a line");
        input.flush().expect("the line should be flushed");
    }

    /// The next reply. Fails the test instead of waiting for ever.
    fn receive(&mut self) -> Value {
        let line = self
            .lines
            .recv_timeout(Duration::from_secs(60))
            .expect("the server should reply");
        assert!(!line.contains('\r'), "a reply holds a carriage return");
        parse_json(&line)
    }

    fn ask(&mut self, message: &str) -> Value {
        self.send(message);
        self.receive()
    }

    /// Calls a tool and returns its `result`.
    fn call(&mut self, name: &str, arguments: &str) -> Value {
        let reply = self.ask(&format!(
            r#"{{"jsonrpc":"2.0","id":1,"method":"tools/call","params":{{"name":"{name}","arguments":{arguments}}}}}"#
        ));
        reply.get("result").clone()
    }

    /// Closes stdin and returns the exit status and what was left unread.
    fn finish(mut self) -> (Option<i32>, Vec<String>) {
        drop(self.input.take());
        let status = self.child.wait().expect("the server should exit");
        let rest: Vec<String> = self.lines.iter().collect();
        (status.code(), rest)
    }
}

/// The text of a tool result.
fn text_of(result: &Value) -> &str {
    let content = result.get("content").as_list();
    assert_eq!(content.len(), 1);
    assert_eq!(content[0].get("type").as_str(), "text");
    content[0].get("text").as_str()
}

/// A Windows path as it is written inside a JSON string.
fn json_path(path: &std::path::Path) -> String {
    path.to_str().expect("a Unicode path").replace('\\', "\\\\")
}

fn small_tree(name: &str) -> Fixture {
    let fixture = Fixture::new(name);
    fixture.file("scanned/top.txt", 2000);
    fixture.file("scanned/a/x.bin", 3000);
    fixture.file("scanned/a/b/y.bin", 1000);
    fixture.file("scanned/c/z.log", 4000);
    fixture
}

#[test]
fn initialize_agrees_on_a_protocol_revision() {
    let mut session = Session::start();

    let known = session.ask(
        r#"{"jsonrpc":"2.0","id":1,"method":"initialize","params":{"protocolVersion":"2025-06-18","capabilities":{},"clientInfo":{"name":"test","version":"1"}}}"#,
    );
    let unknown = session.ask(
        r#"{"jsonrpc":"2.0","id":2,"method":"initialize","params":{"protocolVersion":"1999-01-01","capabilities":{},"clientInfo":{"name":"test","version":"1"}}}"#,
    );

    assert_eq!(known.get("jsonrpc").as_str(), "2.0");
    assert_eq!(known.get("id").as_u64(), 1);
    let result = known.get("result");
    // The client's revision when the server speaks it, otherwise the newest
    // one the server speaks.
    assert_eq!(result.get("protocolVersion").as_str(), "2025-06-18");
    assert_eq!(
        unknown.get("result").get("protocolVersion").as_str(),
        "2025-11-25"
    );
    assert_eq!(result.get("serverInfo").get("name").as_str(), "cleandrive");
    assert_eq!(
        result.get("serverInfo").get("version").as_str(),
        env!("CARGO_PKG_VERSION")
    );
    assert_eq!(result.get("capabilities").keys(), ["tools"]);
    assert!(result.get("instructions").as_str().contains("never"));

    let (status, rest) = session.finish();
    assert_eq!(status, Some(0));
    assert!(rest.is_empty(), "unexpected output: {rest:?}");
}

#[test]
fn notifications_get_no_reply_and_ping_gets_an_empty_result() {
    let mut session = Session::start();

    session.send(r#"{"jsonrpc":"2.0","method":"notifications/initialized"}"#);
    session
        .send(r#"{"jsonrpc":"2.0","method":"notifications/cancelled","params":{"requestId":9}}"#);
    session.send("");
    let reply = session.ask(r#"{"jsonrpc":"2.0","id":"ping-1","method":"ping"}"#);

    // The first line that comes back answers the ping, with its id as sent.
    assert_eq!(reply.get("id").as_str(), "ping-1");
    assert_eq!(reply.get("result").keys(), Vec::<&str>::new());
    let (status, rest) = session.finish();
    assert_eq!(status, Some(0));
    assert!(rest.is_empty(), "unexpected output: {rest:?}");
}

#[test]
fn the_tools_are_listed_with_a_schema_each() {
    let mut session = Session::start();

    let reply = session.ask(r#"{"jsonrpc":"2.0","id":3,"method":"tools/list"}"#);

    let tools = reply.get("result").get("tools").as_list();
    let names: Vec<&str> = tools.iter().map(|tool| tool.get("name").as_str()).collect();
    assert_eq!(
        names,
        [
            "volumes",
            "explain",
            "usage",
            "dev_scan",
            "projects",
            "repos",
            "plan",
            "caches",
            "agents",
            "virtual",
            "toolchains",
            "windows",
            "duplicates",
            "diff",
            "snapshot",
            "trend",
            "guard",
            "policy",
            "compress",
            "archive",
            "save_report"
        ]
    );
    for tool in tools {
        let name = tool.get("name").as_str();
        assert!(!tool.get("description").as_str().is_empty(), "{name}");
        let schema = tool.get("inputSchema");
        assert_eq!(schema.get("type").as_str(), "object", "{name}");
        assert!(!schema.get("additionalProperties").as_bool(), "{name}");
        for needed in schema.get("required").as_list() {
            assert!(
                schema.get("properties").find(needed.as_str()).is_some(),
                "{name} requires an argument it does not describe"
            );
        }
        // Only the tools that write a report or history file are not
        // read-only.
        assert_eq!(
            tool.get("annotations").get("readOnlyHint").as_bool(),
            !matches!(name, "save_report" | "snapshot"),
            "{name}"
        );
        assert_ne!(
            tool.get("annotations").find("destructiveHint"),
            Some(&Value::Bool(true)),
            "{name}"
        );
    }
    let usage = &tools[2];
    assert_eq!(
        usage.get("inputSchema").get("properties").keys(),
        ["folder", "top", "stale_days", "folder_depth", "max_seconds"]
    );
    assert_eq!(
        usage.get("inputSchema").get("required").as_list(),
        [Value::Text("folder".to_string())]
    );
    let top = usage.get("inputSchema").get("properties").get("top");
    assert_eq!(top.get("type").as_str(), "integer");
    assert_eq!(top.get("maximum").as_u64(), 1000);
}

#[test]
fn a_tool_call_returns_the_same_report_as_the_command() {
    let fixture = small_tree("mcp-usage");
    let scanned = fixture.path("scanned");
    let before = fixture.snapshot();
    let mut session = Session::start();

    let result = session.call(
        "usage",
        &format!(r#"{{"folder":"{}","top":2}}"#, json_path(&scanned)),
    );

    assert!(!result.get("isError").as_bool());
    let report = parse_json(text_of(&result));
    assert_eq!(report.get("command").as_str(), "usage");
    assert_eq!(report.get("root").as_str(), scanned.to_str().unwrap());
    assert_eq!(report.get("totals").get("bytes").as_u64(), 10_000);
    assert_eq!(report.get("top").as_u64(), 2);
    assert_eq!(report.get("folders").as_list().len(), 2);
    // A scan that is given no time budget gets one.
    assert_eq!(report.get("max_seconds").as_u64(), 50);

    let own_budget = session.call(
        "dev_scan",
        &format!(r#"{{"folder":"{}","max_seconds":7}}"#, json_path(&scanned)),
    );
    let scan = parse_json(text_of(&own_budget));
    assert_eq!(scan.get("command").as_str(), "dev scan");
    assert_eq!(scan.get("max_seconds").as_u64(), 7);

    let volumes = session.call("volumes", "{}");
    assert_eq!(
        parse_json(text_of(&volumes)).get("command").as_str(),
        "volumes"
    );

    let (status, _) = session.finish();
    assert_eq!(status, Some(0));
    assert_eq!(fixture.snapshot(), before, "a tool changed the tree");
}

#[test]
fn a_wrong_argument_is_a_tool_error_the_model_can_read() {
    let fixture = small_tree("mcp-errors");
    let scanned = json_path(&fixture.path("scanned"));
    let missing = json_path(&fixture.path("not-here"));
    let mut session = Session::start();

    let cases = [
        ("usage", "{}".to_string(), "folder is required"),
        (
            "usage",
            format!(r#"{{"folder":"{scanned}","top":"many"}}"#),
            "top must be a whole number",
        ),
        (
            "usage",
            format!(r#"{{"folder":"{scanned}","top":-1}}"#),
            "top must be a whole number",
        ),
        (
            "usage",
            format!(r#"{{"folder":"{scanned}","top":5000}}"#),
            "--top needs a whole number from 1 to 1000",
        ),
        (
            "usage",
            format!(r#"{{"folder":"{scanned}","delete":true}}"#),
            "an argument it does not have",
        ),
        ("usage", r#"{"folder":7}"#.to_string(), "must be a path"),
        (
            "usage",
            format!(r#"{{"folder":"{missing}"}}"#),
            "folder refused: the folder does not exist",
        ),
        (
            "save_report",
            r#"{"report":"volumes","file":"C:/x.json"}"#.to_string(),
            "one of the listed reports",
        ),
        (
            "save_report",
            r#"{"report":"usage","file":"C:/x.json"}"#.to_string(),
            "folder is required for this report",
        ),
    ];
    for (tool, arguments, expected) in cases {
        let result = session.call(tool, &arguments);

        assert!(result.get("isError").as_bool(), "{tool} {arguments}");
        let text = text_of(&result);
        assert!(text.starts_with("error: "), "{tool} {arguments}: {text}");
        assert!(text.contains(expected), "{tool} {arguments}: {text}");
        // One line, without the usage text meant for a terminal.
        assert!(!text.contains('\n'), "{tool} {arguments}: {text}");
    }
    assert!(!std::path::Path::new("C:/x.json").exists());
}

#[test]
fn protocol_errors_use_the_json_rpc_codes() {
    let mut session = Session::start();

    let unknown_tool = session.ask(
        r#"{"jsonrpc":"2.0","id":1,"method":"tools/call","params":{"name":"delete","arguments":{}}}"#,
    );
    let unknown_method = session.ask(r#"{"jsonrpc":"2.0","id":2,"method":"resources/list"}"#);
    let not_json = session.ask("{not json");
    let batch = session.ask(r#"[{"jsonrpc":"2.0","id":3,"method":"ping"}]"#);
    let no_method = session.ask(r#"{"jsonrpc":"2.0","id":4}"#);
    let still_alive = session.ask(r#"{"jsonrpc":"2.0","id":5,"method":"ping"}"#);

    let code = |reply: &Value| match reply.get("error").get("code") {
        Value::Negative(distance) => *distance,
        other => panic!("expected a negative code, found {other:?}"),
    };
    // Invalid params, method not found, parse error, invalid request.
    assert_eq!(code(&unknown_tool), 32_602);
    assert_eq!(code(&unknown_method), 32_601);
    assert_eq!(code(&not_json), 32_700);
    assert_eq!(code(&batch), 32_600);
    assert_eq!(code(&no_method), 32_600);
    assert!(!unknown_tool.get("error").get("message").as_str().is_empty());
    assert!(unknown_tool.find("result").is_none());
    assert!(unknown_method.find("result").is_none());
    assert_eq!(unknown_tool.get("id").as_u64(), 1);
    assert_eq!(unknown_method.get("id").as_u64(), 2);
    assert_eq!(not_json.get("id"), &Value::Null);
    assert_eq!(batch.get("id"), &Value::Null);
    assert_eq!(no_method.get("id").as_u64(), 4);
    assert_eq!(still_alive.get("id").as_u64(), 5);
    assert!(still_alive.find("error").is_none());
}

#[test]
fn a_report_can_be_saved_and_two_of_them_compared() {
    let fixture = small_tree("mcp-save");
    let scanned = json_path(&fixture.path("scanned"));
    let first = json_path(&fixture.path("saved/first.json"));
    let second = json_path(&fixture.path("saved/second.json"));
    let mut session = Session::start();

    let saved = session.call(
        "save_report",
        &format!(r#"{{"report":"usage","folder":"{scanned}","file":"{first}"}}"#),
    );
    assert!(!saved.get("isError").as_bool(), "{}", text_of(&saved));
    assert_eq!(
        std::fs::read_to_string(fixture.path("saved/first.json")).unwrap(),
        text_of(&saved)
    );

    // An existing file is never replaced.
    let again = session.call(
        "save_report",
        &format!(r#"{{"report":"usage","folder":"{scanned}","file":"{first}"}}"#),
    );
    assert!(again.get("isError").as_bool());
    assert!(text_of(&again).contains("never overwritten"));

    fixture.file("scanned/a/more.bin", 600);
    let later = session.call(
        "save_report",
        &format!(r#"{{"report":"usage","folder":"{scanned}","file":"{second}"}}"#),
    );
    assert!(!later.get("isError").as_bool(), "{}", text_of(&later));

    let compared = session.call(
        "diff",
        &format!(r#"{{"older":"{first}","newer":"{second}"}}"#),
    );
    assert!(!compared.get("isError").as_bool(), "{}", text_of(&compared));
    let report = parse_json(text_of(&compared));
    assert_eq!(report.get("command").as_str(), "diff");
    let bytes = &report.get("totals").as_list()[0];
    assert_eq!(bytes.get("change").as_u64(), 600);
    assert_eq!(bytes.get("direction").as_str(), "grew");
}

#[test]
fn a_plan_can_be_made_with_folders_the_user_named() {
    let fixture = Fixture::new("mcp-plan");
    fixture.dir("scanned/shop/.git");
    fixture.file("scanned/shop/package.json", 30);
    fixture.file("scanned/shop/node_modules/a.js", 5000);
    fixture.file("scanned/loose/tmp/x.tmp", 700);
    fixture.age_all(100);
    let before = fixture.snapshot();
    let scanned = json_path(&fixture.path("scanned"));
    let named = json_path(&fixture.path("scanned/loose/tmp"));
    let mut session = Session::start();

    let result = session.call(
        "plan",
        &format!(r#"{{"folder":"{scanned}","include":["{named}"]}}"#),
    );

    assert!(!result.get("isError").as_bool(), "{}", text_of(&result));
    let plan = parse_json(text_of(&result));
    assert_eq!(plan.get("command").as_str(), "plan");
    let sources: Vec<&str> = plan
        .get("items")
        .as_list()
        .iter()
        .map(|item| item.get("source").as_str())
        .collect();
    assert_eq!(sources, ["tier-1", "named"]);

    let wrong = session.call(
        "plan",
        &format!(r#"{{"folder":"{scanned}","include":"{named}"}}"#),
    );
    assert!(wrong.get("isError").as_bool());
    assert!(text_of(&wrong).contains("must be a list of paths"));
    let not_a_leftover = session.call(
        "plan",
        &format!(r#"{{"folder":"{scanned}","include":["{scanned}"]}}"#),
    );
    assert!(not_a_leftover.get("isError").as_bool());
    assert!(text_of(&not_a_leftover).contains("is not a leftover folder"));

    drop(session);
    assert_eq!(fixture.snapshot(), before, "a plan changed the tree");
}

#[test]
fn a_server_limited_to_a_folder_refuses_every_path_outside_it() {
    let fixture = small_tree("mcp-allow");
    fixture.file("elsewhere/secret.bin", 5000);
    let allowed_folder = fixture.path("scanned");
    let inside = json_path(&fixture.path("scanned/a"));
    let outside = json_path(&fixture.path("elsewhere"));
    // `..` is resolved before the check, so it cannot lead out.
    let escaping = json_path(&fixture.path("scanned/../elsewhere"));
    let report_inside = json_path(&fixture.path("scanned/saved.json"));
    let report_outside = json_path(&fixture.path("elsewhere/saved.json"));
    // Letter case does not matter.
    let allowed_text = allowed_folder.to_str().unwrap().to_uppercase();
    let mut session = Session::start_with(&["--allow", &allowed_text]);

    let permitted = session.call("usage", &format!(r#"{{"folder":"{inside}"}}"#));
    assert!(
        !permitted.get("isError").as_bool(),
        "{}",
        text_of(&permitted)
    );
    assert_eq!(
        parse_json(text_of(&permitted))
            .get("totals")
            .get("bytes")
            .as_u64(),
        4000
    );

    let scanned = json_path(&allowed_folder);
    let refused = [
        ("usage", format!(r#"{{"folder":"{outside}"}}"#)),
        ("usage", format!(r#"{{"folder":"{escaping}"}}"#)),
        ("dev_scan", r#"{"folder":"C:/"}"#.to_string()),
        ("duplicates", format!(r#"{{"folder":"{outside}"}}"#)),
        (
            "plan",
            format!(r#"{{"folder":"{scanned}","include":["{outside}"]}}"#),
        ),
        (
            "save_report",
            format!(r#"{{"report":"usage","folder":"{scanned}","file":"{report_outside}"}}"#),
        ),
        (
            "save_report",
            format!(r#"{{"report":"usage","folder":"{outside}","file":"{report_inside}"}}"#),
        ),
        (
            "diff",
            format!(r#"{{"older":"{report_outside}","newer":"{report_inside}"}}"#),
        ),
        // The user profile of this test run is not inside the folder.
        ("caches", "{}".to_string()),
    ];
    for (tool, arguments) in refused {
        let result = session.call(tool, &arguments);

        assert!(result.get("isError").as_bool(), "{tool} {arguments}");
        assert!(
            text_of(&result).contains("this server is limited to certain folders"),
            "{tool} {arguments}: {}",
            text_of(&result)
        );
    }
    // Nothing was written for the refused calls.
    assert!(!fixture.path("elsewhere/saved.json").exists());
    assert!(!fixture.path("scanned/saved.json").exists());

    // The list of drives names no folder and stays available.
    let volumes = session.call("volumes", "{}");
    assert!(!volumes.get("isError").as_bool());
}

#[test]
fn the_removal_tools_exist_only_when_the_server_allows_removal() {
    let fixture = Fixture::new("mcp-removal");
    fixture.dir("scanned/shop/.git");
    fixture.file("scanned/shop/package.json", 30);
    fixture.file("scanned/shop/node_modules/a.js", 5000);
    fixture.age_all(100);
    fixture.dir("scanned/holding");
    let scanned = fixture.path("scanned");
    let plan_file = json_path(&fixture.path("scanned/plan.json"));
    let holding = json_path(&fixture.path("scanned/holding"));
    let names = |session: &mut Session| -> Vec<String> {
        session
            .ask(r#"{"jsonrpc":"2.0","id":1,"method":"tools/list"}"#)
            .get("result")
            .get("tools")
            .as_list()
            .iter()
            .map(|tool| tool.get("name").as_str().to_string())
            .collect()
    };

    let mut plain = Session::start();
    assert!(!names(&mut plain).contains(&"apply".to_string()));
    let hidden = plain.ask(
        r#"{"jsonrpc":"2.0","id":2,"method":"tools/call","params":{"name":"apply","arguments":{}}}"#,
    );
    assert!(
        hidden.find("error").is_some(),
        "apply answered without --allow-removal"
    );
    drop(plain);

    let scanned_text = scanned.to_str().unwrap();
    let mut session = Session::start_with(&["--allow", scanned_text, "--allow-removal"]);
    let listed = names(&mut session);
    assert!(listed.contains(&"apply".to_string()) && listed.contains(&"restore".to_string()));
    let tools = session.ask(r#"{"jsonrpc":"2.0","id":3,"method":"tools/list"}"#);
    let apply_tool = tools
        .get("result")
        .get("tools")
        .as_list()
        .iter()
        .find(|tool| tool.get("name").as_str() == "apply")
        .unwrap()
        .clone();
    assert!(
        apply_tool
            .get("annotations")
            .get("destructiveHint")
            .as_bool()
    );

    let saved = session.call(
        "save_report",
        &format!(
            r#"{{"report":"plan","folder":"{}","file":"{plan_file}"}}"#,
            json_path(&scanned)
        ),
    );
    let plan_id = parse_json(text_of(&saved))
        .get("plan_id")
        .as_str()
        .to_string();
    let before = fixture.snapshot();

    let dry = session.call(
        "apply",
        &format!(r#"{{"plan_file":"{plan_file}","plan_id":"{plan_id}","items":"1","holding":"{holding}"}}"#),
    );
    let dry = parse_json(text_of(&dry));
    assert_eq!(dry.get("mode").as_str(), "dry-run");
    assert_eq!(
        fixture.snapshot(),
        before,
        "a dry run through MCP changed the tree"
    );

    let outside = session.call(
        "apply",
        &format!(
            r#"{{"plan_file":"{plan_file}","plan_id":"{plan_id}","items":"1","holding":"C:/"}}"#
        ),
    );
    assert!(outside.get("isError").as_bool());

    let moved = session.call(
        "apply",
        &format!(r#"{{"plan_file":"{plan_file}","plan_id":"{plan_id}","items":"1","holding":"{holding}","confirm":true}}"#),
    );
    let moved = parse_json(text_of(&moved));
    assert_eq!(
        moved.get("items").as_list()[0].get("result").as_str(),
        "moved"
    );
    assert!(
        fixture
            .path("scanned/holding/1-node_modules/a.js")
            .is_file()
    );
}

#[test]
fn mcp_takes_only_the_allow_option() {
    let refused: [&[&str]; 3] = [&["mcp", "--json"], &["mcp", "--allow"], &["mcp", "C:/"]];

    for arguments in refused {
        let run = support::cleandrive(arguments);

        assert_eq!(run.status, Some(2), "arguments: {arguments:?}");
        assert_eq!(run.stdout, "", "arguments: {arguments:?}");
    }
}

#[test]
fn snapshot_records_into_the_history_folder_and_trend_reads_it() {
    let fixture = small_tree("mcp-snapshot");
    let local = fixture.path("local");
    let scanned = fixture.path("scanned");
    let allow = scanned.to_str().unwrap().to_string();
    let mut session =
        Session::start_with_environment(&["--allow", &allow], &[("LOCALAPPDATA", &local)]);

    let outside = session.call(
        "snapshot",
        &format!(r#"{{"folders":["{}"]}}"#, json_path(&fixture.path("local"))),
    );
    assert!(outside.get("isError").as_bool());

    let recorded = session.call(
        "snapshot",
        &format!(r#"{{"folders":["{}"]}}"#, json_path(&scanned)),
    );
    assert!(!recorded.get("isError").as_bool(), "{}", text_of(&recorded));
    let report = parse_json(text_of(&recorded));
    let history = local.join("CleanDrive").join("history");
    assert_eq!(report.get("history").as_str(), history.to_str().unwrap());
    let written = report.get("written").as_list();
    assert_eq!(written.len(), 2);
    assert_eq!(written[1].get("root").as_str(), scanned.to_str().unwrap());

    let trend = session.call("trend", r#"{"days":30}"#);
    assert!(!trend.get("isError").as_bool(), "{}", text_of(&trend));
    let report = parse_json(text_of(&trend));
    assert_eq!(report.get("snapshots").get("volume_files").as_u64(), 1);
    assert_eq!(report.get("snapshots").get("usage_files").as_u64(), 1);
    assert_eq!(report.get("days").as_u64(), 30);
    session.finish();
}

#[test]
fn guard_answers_low_space_as_a_result_not_an_error() {
    let fixture = Fixture::new("mcp-guard");
    let drive = fixture.root().to_str().unwrap()[..1].to_string();
    let mut session = Session::start();

    let enough = session.call(
        "guard",
        &format!(r#"{{"drive":"{drive}","min_free_gb":0}}"#),
    );
    assert!(!enough.get("isError").as_bool(), "{}", text_of(&enough));
    assert!(parse_json(text_of(&enough)).get("ok").as_bool());

    let short = session.call(
        "guard",
        &format!(r#"{{"drive":"{drive}","min_free_gb":1000000}}"#),
    );
    assert!(!short.get("isError").as_bool(), "{}", text_of(&short));
    let report = parse_json(text_of(&short));
    assert!(!report.get("ok").as_bool());
    assert!(
        report
            .get("message")
            .as_str()
            .starts_with("Low disk space: ")
    );
    session.finish();
}

#[test]
fn compress_estimates_on_any_server_and_applies_only_with_removal_allowed() {
    let fixture = small_tree("mcp-compress");
    let scanned = fixture.path("scanned");
    let arguments = format!(r#"{{"folder":"{}"}}"#, json_path(&scanned));

    let mut plain = Session::start();
    let estimate = plain.call("compress", &arguments);
    assert!(!estimate.get("isError").as_bool(), "{}", text_of(&estimate));
    assert_eq!(
        parse_json(text_of(&estimate)).get("mode").as_str(),
        "estimate"
    );
    let hidden = plain.ask(&format!(
        r#"{{"jsonrpc":"2.0","id":2,"method":"tools/call","params":{{"name":"compress_apply","arguments":{arguments}}}}}"#
    ));
    assert!(hidden.find("error").is_some());
    plain.finish();

    let allow = scanned.to_str().unwrap().to_string();
    let mut session = Session::start_with(&["--allow", &allow, "--allow-removal"]);
    let dry = session.call("compress_apply", &arguments);
    assert!(!dry.get("isError").as_bool(), "{}", text_of(&dry));
    let report = parse_json(text_of(&dry));
    assert_eq!(report.get("mode").as_str(), "apply");
    assert!(report.get("dry_run").as_bool());
    let undo = session.call(
        "compress_apply",
        &format!(r#"{{"folder":"{}","undo":true}}"#, json_path(&scanned)),
    );
    assert_eq!(parse_json(text_of(&undo)).get("mode").as_str(), "undo");
    session.finish();
}
