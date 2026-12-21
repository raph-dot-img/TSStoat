fn main() -> std::io::Result<()> {
    println!("cargo:rerun-if-changed=proto/tss_v1.proto");
    prost_build::Config::new()
        // Messages with secrets: no derived `Debug`, erased by their owners.
        .skip_debug([
            ".tss.v1.Attachment",
            ".tss.v1.AccountArchive",
            ".tss.v1.Content",
            ".tss.v1.GroupKey",
            ".tss.v1.SignedArchive",
        ])
        .compile_protos(&["proto/tss_v1.proto"], &["proto"])
}
