// SPDX-License-Identifier: GPL-3.0-only

use elaris::engine_api::devtools::{NetworkEvent, Request, Response, Transfer};
use std::collections::VecDeque;

const LIMIT: usize = 256;

pub(crate) struct Entry {
    pub request: Request,
    pub response: Option<Response>,
    pub transfer: Option<Transfer>,
    search: String,
}

impl Entry {
    pub fn failed(&self) -> bool {
        self.transfer.as_ref().is_some_and(|t| t.error.is_some())
            || self.response.as_ref().is_some_and(|r| r.status >= 400)
    }

    pub fn matches(&self, query: &str) -> bool {
        query.is_empty() || self.search.contains(query)
    }
}

#[derive(Default)]
pub(crate) struct Network {
    pub entries: VecDeque<Entry>,
    pub selected: Option<u64>,
    pub paused: bool,
    pub failed_only: bool,
    pub detail: usize,
    pub revision: u64,
}

impl Network {
    pub fn clear(&mut self) {
        self.entries.clear();
        self.selected = None;
        self.revision += 1;
    }

    fn find(&mut self, id: u64) -> Option<&mut Entry> {
        self.entries.iter_mut().rev().find(|e| e.request.id == id)
    }

    pub(super) fn receive(&mut self, event: NetworkEvent) {
        match event {
            NetworkEvent::Start(request) => {
                if self.entries.len() == LIMIT
                    && let Some(old) = self.entries.pop_front()
                    && self.selected == Some(old.request.id)
                {
                    self.selected = None;
                }
                let search = format!("{} {} {}", request.method, request.url, request.initiator)
                    .to_lowercase();
                self.entries.push_back(Entry {
                    request,
                    response: None,
                    transfer: None,
                    search,
                });
            }
            NetworkEvent::Headers(response) => {
                let Some(entry) = self.find(response.id) else {
                    return;
                };
                entry.search.push_str(&format!(" {}", response.status));
                entry.response = Some(response);
            }
            NetworkEvent::Finish(transfer) => {
                let Some(entry) = self.find(transfer.id) else {
                    return;
                };
                entry.transfer = Some(transfer);
            }
        }
        self.revision += 1;
    }
}
