//! Measures the time to write and to load 50,000 messages.
use std::time::Instant;

use tss_store::{Batch, Profile, Space};

const MESSAGE: Space = Space::new("message");

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let base = tempfile::tempdir()?;
    let profile = Profile::open(base.path(), "load")?;
    let passphrase = tss_store::passphrase::generate(tss_store::passphrase::WordList::English)?;
    let mut database = profile.create(&passphrase)?;

    let start = Instant::now();
    for block in 0..50_u32 {
        let mut batch = Batch::new();
        for index in 0..1_000_u32 {
            let key = (block * 1_000 + index).to_be_bytes();
            batch.put_in_group(MESSAGE, &(index % 40).to_be_bytes(), &key, &[b'x'; 300]);
        }
        database.commit(&batch)?;
    }
    println!("write 50,000 records: {:?}", start.elapsed());
    drop(database);

    let start = Instant::now();
    let database = profile.unlock(&passphrase)?;
    println!("unlock: {:?}", start.elapsed());
    let start = Instant::now();
    let entries = database.scan(MESSAGE)?;
    println!("load {} records: {:?}", entries.len(), start.elapsed());
    Ok(())
}
