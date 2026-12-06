use std::io;

use crate::state::State;

pub trait PowerRequests {
    type Request;

    fn acquire_system_request(&mut self) -> io::Result<Self::Request>;
    // Takes ownership so the request is disposed of even if the clear operation fails.
    fn release_system_request(&mut self, request: Self::Request) -> io::Result<()>;
}

#[derive(Debug, PartialEq, Eq)]
pub enum Change {
    Unchanged,
    Enabled,
    Disabled,
}

pub struct SleepPrevention<B: PowerRequests> {
    request: Option<B::Request>,
    backend: B,
}

impl<B: PowerRequests> SleepPrevention<B> {
    pub fn new(backend: B) -> Self {
        Self {
            request: None,
            backend,
        }
    }

    pub fn is_active(&self) -> bool {
        self.request.is_some()
    }

    pub fn update(&mut self, state: State) -> io::Result<Change> {
        if state == State::Connected {
            if self.request.is_none() {
                self.request = Some(self.backend.acquire_system_request()?);
                return Ok(Change::Enabled);
            }
        } else if let Some(request) = self.request.take() {
            self.backend.release_system_request(request)?;
            return Ok(Change::Disabled);
        }
        Ok(Change::Unchanged)
    }
}
