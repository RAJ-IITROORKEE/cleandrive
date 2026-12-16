//! Space taken by virtual machines that developers run without seeing
//! them: WSL distributions and Docker.
//!
//! - WSL: each distribution is listed in the registry (`HKCU\...\Lxss`)
//!   with the folder of its virtual disk. A virtual disk grows as the
//!   distribution writes and does not shrink by itself unless it is sparse,
//!   so its size on Windows can be far more than Linux uses.
//! - Docker Desktop keeps its own virtual disks under `%LOCALAPPDATA%\Docker`.
//! - The Docker engine is asked how much its images, containers, volumes
//!   and build cache take, over its named pipe, the way the `docker` command
//!   asks it. No `docker` command is run. Nothing is changed.

use std::fs::{self, OpenOptions};
use std::io::{Read, Write};
use std::os::windows::fs::MetadataExt;
use std::path::{Path, PathBuf};
use std::sync::mpsc;
use std::thread;
use std::time::Duration;

use crate::json::{self, Value};
use crate::system::{self, RegistryValue};

const LXSS: &str = "Software\\Microsoft\\Windows\\CurrentVersion\\Lxss";
const DOCKER_PIPES: [&str; 2] = [
    "\\\\.\\pipe\\docker_engine",
    "\\\\.\\pipe\\dockerDesktopLinuxEngine",
];
/// Docker Desktop's virtual disks, below `%LOCALAPPDATA%\Docker\wsl`.
const DOCKER_DISKS: [&str; 4] = [
    "data\\ext4.vhdx",
    "disk\\docker_data.vhdx",
    "main\\ext4.vhdx",
    "distro\\ext4.vhdx",
];
/// The engine's answer is never larger than this.
const MAX_ANSWER_BYTES: usize = 64 * 1024 * 1024;
/// A file attribute: the file is sparse.
const SPARSE: u32 = 0x200;

pub const WSL_COMPACT: &str = "close the distribution with `wsl --shutdown`, then either let the disk \
shrink by itself with `wsl --manage <name> --set-sparse true`, or compact it in an administrator \
prompt with `Optimize-VHD -Path <disk> -Mode Full` (Hyper-V) or diskpart's `compact vdisk`";
pub const DOCKER_COMPACT: &str = "Docker Desktop: Troubleshoot > Clean / Purge data, or first remove \
unused data with `docker system prune`; the disk then shrinks when Docker Desktop compacts it";
pub const DOCKER_PRUNE: &str = "`docker system prune` (stopped containers, unused networks, dangling \
images, build cache); add `--volumes` only for volumes no container uses, and `-a` for every unused image";

pub struct Disk {
    pub owner: &'static str,
    pub name: String,
    pub path: PathBuf,
    pub size: u64,
    pub allocated: Option<u64>,
    pub sparse: bool,
    pub newest_write: u64,
    pub wsl_version: Option<u32>,
}

#[derive(Default, Clone, Copy)]
pub struct Usage {
    pub count: u64,
    pub active: u64,
    pub bytes: u64,
    pub reclaimable: u64,
}

pub struct Docker {
    /// `running`, `not-running`, `no-access` or `no-answer`.
    pub state: &'static str,
    pub images: Usage,
    pub containers: Usage,
    pub volumes: Usage,
    pub build_cache: Usage,
}

pub struct Outcome {
    pub disks: Vec<Disk>,
    pub docker: Docker,
}

pub fn measure(wait: Duration) -> Outcome {
    let mut disks = Vec::new();
    for (key, values) in
        system::registry_subkeys(LXSS, &["DistributionName", "BasePath", "Version"])
    {
        let text = |index: usize| match values.get(index) {
            Some(Some(RegistryValue::Text(text))) => Some(text.clone()),
            _ => None,
        };
        let version = match values.get(2) {
            Some(Some(RegistryValue::Number(number))) => Some(*number),
            _ => None,
        };
        let Some(base) = text(1) else {
            continue;
        };
        let base = PathBuf::from(base.trim_start_matches("\\\\?\\"));
        let name = text(0).unwrap_or(key);
        if let Some(disk) = disk("wsl", name, base.join("ext4.vhdx"), version) {
            disks.push(disk);
        }
    }
    if let Some(local) = std::env::var_os("LOCALAPPDATA")
        .map(PathBuf::from)
        .filter(|path| path.is_absolute())
    {
        for relative in DOCKER_DISKS {
            let path = local.join("Docker").join("wsl").join(relative);
            if let Some(disk) = disk(
                "docker-desktop",
                relative.split('\\').next().unwrap_or("data").to_string(),
                path,
                None,
            ) {
                disks.push(disk);
            }
        }
    }
    disks.sort_by(|left, right| {
        right
            .size
            .cmp(&left.size)
            .then_with(|| left.path.cmp(&right.path))
    });
    Outcome {
        disks,
        docker: docker(wait),
    }
}

fn disk(
    owner: &'static str,
    name: String,
    path: PathBuf,
    wsl_version: Option<u32>,
) -> Option<Disk> {
    let metadata = fs::symlink_metadata(&path).ok()?;
    if !metadata.is_file() {
        return None;
    }
    Some(Disk {
        owner,
        name,
        allocated: system::allocated_size(&path),
        sparse: metadata.file_attributes() & SPARSE != 0,
        size: metadata.len(),
        newest_write: metadata.last_write_time(),
        path,
        wsl_version,
    })
}

/// Asks the Docker engine for its disk usage. Waits at most `wait`.
fn docker(wait: Duration) -> Docker {
    let mut docker = Docker {
        state: "not-running",
        images: Usage::default(),
        containers: Usage::default(),
        volumes: Usage::default(),
        build_cache: Usage::default(),
    };
    for pipe in DOCKER_PIPES {
        if fs::metadata(pipe).is_err() && !Path::new(pipe).exists() {
            continue;
        }
        let (sender, receiver) = mpsc::channel();
        let name = pipe.to_string();
        thread::spawn(move || {
            let _ = sender.send(ask(&name));
        });
        match receiver.recv_timeout(wait) {
            Ok(Ok(answer)) => {
                docker.state = "running";
                summarise(&answer, &mut docker);
                return docker;
            }
            Ok(Err(state)) => docker.state = state,
            Err(_) => {
                docker.state = "no-answer";
                return docker;
            }
        }
    }
    docker
}

fn ask(pipe: &str) -> Result<Value, &'static str> {
    let mut connection = OpenOptions::new()
        .read(true)
        .write(true)
        .open(pipe)
        .map_err(|error| {
            if error.kind() == std::io::ErrorKind::PermissionDenied {
                "no-access"
            } else {
                "not-running"
            }
        })?;
    connection
        .write_all(b"GET /system/df HTTP/1.0\r\nHost: docker\r\n\r\n")
        .map_err(|_| "no-answer")?;
    let mut answer = Vec::new();
    connection
        .take(MAX_ANSWER_BYTES as u64)
        .read_to_end(&mut answer)
        .map_err(|_| "no-answer")?;
    let text = String::from_utf8(answer).map_err(|_| "no-answer")?;
    let (head, body) = text.split_once("\r\n\r\n").ok_or("no-answer")?;
    if !head.starts_with("HTTP/1.") || !head.split(' ').nth(1).is_some_and(|code| code == "200") {
        return Err("no-answer");
    }
    json::parse(body.trim()).map_err(|_| "no-answer")
}

/// The same sums `docker system df` shows.
fn summarise(answer: &Value, docker: &mut Docker) {
    let number = |value: &Value, name: &str| value.get(name).and_then(Value::as_u64).unwrap_or(0);
    let list = |name: &str| {
        answer
            .get(name)
            .and_then(Value::as_list)
            .unwrap_or_default()
            .to_vec()
    };
    for image in list("Images") {
        let size = number(&image, "Size");
        let shared = number(&image, "SharedSize");
        docker.images.count += 1;
        docker.images.bytes = docker
            .images
            .bytes
            .saturating_add(size.saturating_sub(shared));
        if number(&image, "Containers") > 0 {
            docker.images.active += 1;
        } else {
            docker.images.reclaimable = docker
                .images
                .reclaimable
                .saturating_add(size.saturating_sub(shared));
        }
    }
    if let Some(layers) = answer.get("LayersSize").and_then(Value::as_u64) {
        docker.images.bytes = layers;
    }
    for container in list("Containers") {
        let size = number(&container, "SizeRw");
        docker.containers.count += 1;
        docker.containers.bytes = docker.containers.bytes.saturating_add(size);
        if container.get("State").and_then(Value::as_str) == Some("running") {
            docker.containers.active += 1;
        } else {
            docker.containers.reclaimable = docker.containers.reclaimable.saturating_add(size);
        }
    }
    for volume in list("Volumes") {
        let Some(usage) = volume.get("UsageData") else {
            continue;
        };
        let size = number(usage, "Size");
        docker.volumes.count += 1;
        docker.volumes.bytes = docker.volumes.bytes.saturating_add(size);
        if number(usage, "RefCount") > 0 {
            docker.volumes.active += 1;
        } else {
            docker.volumes.reclaimable = docker.volumes.reclaimable.saturating_add(size);
        }
    }
    for cache in list("BuildCache") {
        let size = number(&cache, "Size");
        docker.build_cache.count += 1;
        docker.build_cache.bytes = docker.build_cache.bytes.saturating_add(size);
        if cache.get("InUse") == Some(&Value::Bool(true)) {
            docker.build_cache.active += 1;
        } else if cache.get("Shared") != Some(&Value::Bool(true)) {
            docker.build_cache.reclaimable = docker.build_cache.reclaimable.saturating_add(size);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{Docker, Usage, summarise};
    use crate::json;

    #[test]
    fn sums_the_engine_answer_as_docker_system_df_does() {
        let answer = json::parse(
            r#"{"LayersSize":1000,
            "Images":[{"Size":700,"SharedSize":100,"Containers":1},{"Size":300,"SharedSize":0,"Containers":0}],
            "Containers":[{"SizeRw":50,"State":"running"},{"SizeRw":20,"State":"exited"}],
            "Volumes":[{"UsageData":{"Size":400,"RefCount":0}},{"UsageData":{"Size":100,"RefCount":2}}],
            "BuildCache":[{"Size":80,"InUse":false,"Shared":false},{"Size":5,"InUse":true,"Shared":false}]}"#,
        )
        .unwrap();
        let mut docker = Docker {
            state: "running",
            images: Usage::default(),
            containers: Usage::default(),
            volumes: Usage::default(),
            build_cache: Usage::default(),
        };

        summarise(&answer, &mut docker);

        assert_eq!(
            (
                docker.images.count,
                docker.images.active,
                docker.images.bytes,
                docker.images.reclaimable
            ),
            (2, 1, 1000, 300)
        );
        assert_eq!(
            (
                docker.containers.count,
                docker.containers.active,
                docker.containers.reclaimable
            ),
            (2, 1, 20)
        );
        assert_eq!(
            (docker.volumes.bytes, docker.volumes.reclaimable),
            (500, 400)
        );
        assert_eq!(
            (docker.build_cache.bytes, docker.build_cache.reclaimable),
            (85, 80)
        );
    }
}
