//! Policy: what kind of file a name suggests, judged by its extension alone.
//!
//! A category helps a person see where space went. It says nothing about
//! whether a file is needed.

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Category {
    Video,
    Audio,
    Image,
    Archive,
    Installer,
    DiskImage,
    Model,
    Database,
    LogOrDump,
    Document,
    Code,
    Program,
    Other,
}

impl Category {
    /// Every category, in the order reports list them.
    pub const ALL: [Category; 13] = [
        Category::Video,
        Category::Audio,
        Category::Image,
        Category::Archive,
        Category::Installer,
        Category::DiskImage,
        Category::Model,
        Category::Database,
        Category::LogOrDump,
        Category::Document,
        Category::Code,
        Category::Program,
        Category::Other,
    ];

    pub fn as_str(self) -> &'static str {
        match self {
            Category::Video => "video",
            Category::Audio => "audio",
            Category::Image => "image",
            Category::Archive => "archive",
            Category::Installer => "installer",
            Category::DiskImage => "disk-image",
            Category::Model => "model",
            Category::Database => "database",
            Category::LogOrDump => "log-or-dump",
            Category::Document => "document",
            Category::Code => "code",
            Category::Program => "program",
            Category::Other => "other",
        }
    }

    /// Position in `ALL`.
    pub fn index(self) -> usize {
        Category::ALL
            .iter()
            .position(|category| *category == self)
            .unwrap_or(Category::ALL.len() - 1)
    }

    /// The category of a file name, from the text after its last dot,
    /// ignoring ASCII letter case.
    pub fn of(file_name: &str) -> Category {
        let Some((_, extension)) = file_name.rsplit_once('.') else {
            return Category::Other;
        };
        // The longest extension below has 11 letters.
        let mut lowered = [0_u8; 12];
        let bytes = extension.as_bytes();
        if bytes.is_empty() || bytes.len() > lowered.len() {
            return Category::Other;
        }
        for (slot, byte) in lowered.iter_mut().zip(bytes) {
            *slot = byte.to_ascii_lowercase();
        }

        match &lowered[..bytes.len()] {
            b"mp4" | b"mkv" | b"avi" | b"mov" | b"wmv" | b"webm" | b"m4v" | b"flv" | b"mpg"
            | b"mpeg" => Category::Video,
            b"mp3" | b"wav" | b"flac" | b"aac" | b"ogg" | b"m4a" | b"wma" => Category::Audio,
            b"jpg" | b"jpeg" | b"png" | b"gif" | b"bmp" | b"tif" | b"tiff" | b"webp" | b"heic"
            | b"psd" | b"svg" | b"ico" | b"raw" => Category::Image,
            b"zip" | b"7z" | b"rar" | b"tar" | b"gz" | b"tgz" | b"bz2" | b"xz" | b"zst"
            | b"cab" => Category::Archive,
            b"msi" | b"msix" | b"msixbundle" | b"appx" | b"appxbundle" | b"msu" | b"dmg"
            | b"pkg" | b"deb" | b"rpm" | b"apk" => Category::Installer,
            b"iso" | b"img" | b"vhd" | b"vhdx" | b"vmdk" | b"vdi" | b"qcow2" | b"wim" | b"esd" => {
                Category::DiskImage
            }
            b"safetensors" | b"gguf" | b"ggml" | b"ckpt" | b"pt" | b"pth" | b"onnx" | b"h5"
            | b"tflite" | b"pb" => Category::Model,
            b"db" | b"sqlite" | b"sqlite3" | b"mdf" | b"ldf" | b"mdb" | b"accdb" => {
                Category::Database
            }
            b"log" | b"dmp" | b"mdmp" | b"hprof" | b"etl" => Category::LogOrDump,
            b"pdf" | b"doc" | b"docx" | b"xls" | b"xlsx" | b"ppt" | b"pptx" | b"txt" | b"md"
            | b"odt" | b"csv" | b"rtf" => Category::Document,
            b"rs" | b"js" | b"ts" | b"tsx" | b"jsx" | b"mjs" | b"py" | b"java" | b"c" | b"cc"
            | b"cpp" | b"h" | b"hpp" | b"cs" | b"go" | b"rb" | b"php" | b"swift" | b"kt"
            | b"html" | b"css" | b"scss" | b"json" | b"yaml" | b"yml" | b"toml" | b"xml"
            | b"sh" | b"ps1" | b"bat" | b"cmd" | b"sql" | b"ipynb" => Category::Code,
            b"exe" | b"dll" | b"sys" | b"pyd" | b"so" | b"lib" | b"obj" | b"pdb" | b"o" | b"a"
            | b"jar" | b"class" | b"wasm" | b"node" | b"rlib" => Category::Program,
            _ => Category::Other,
        }
    }
}
