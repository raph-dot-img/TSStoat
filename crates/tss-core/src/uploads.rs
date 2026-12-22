//! Files that the user gave to the interface and that no message uses yet.

use std::collections::VecDeque;

use tss_ipc::UploadId;
use tss_stoat::media::Upload;

/// Memory for all waiting files. Past it, the oldest ones are forgotten: a page
/// that was closed never says that it does not need its files any more.
const MAX_TOTAL: usize = 512 * 1024 * 1024;

/// Everything stays in memory: a clear file must not reach the disk (I7).
#[derive(Default)]
pub(crate) struct Uploads(VecDeque<(UploadId, Upload)>);

impl Uploads {
    pub fn add(&mut self, name: UploadId, file: Upload) {
        self.0.push_back((name, file));
        while self.0.len() > 1 && self.total() > MAX_TOTAL {
            self.0.pop_front();
        }
    }

    fn total(&self) -> usize {
        self.0.iter().map(|(_, file)| file.bytes.len()).sum()
    }

    pub fn get(&self, name: &UploadId) -> Option<Upload> {
        let (_, file) = self.0.iter().find(|(known, _)| known == name)?;
        Some(file.clone())
    }

    pub fn remove(&mut self, name: &UploadId) {
        self.0.retain(|(known, _)| known != name);
    }

    pub fn clear(&mut self) {
        self.0.clear();
    }
}
