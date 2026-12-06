use std::cell::{Cell, RefCell};
use std::io;
use std::rc::Rc;

use chrome_remote_awake::power::PowerRequests;

pub type Calls = Rc<RefCell<Vec<&'static str>>>;

pub struct Request(Calls);

impl Drop for Request {
    fn drop(&mut self) {
        self.0.borrow_mut().push("close");
    }
}

#[derive(Default)]
pub struct Backend {
    pub calls: Calls,
    pub fail_create: bool,
    pub fail_set: Rc<Cell<bool>>,
    pub fail_clear: bool,
}

impl PowerRequests for Backend {
    type Request = Request;

    fn acquire_system_request(&mut self) -> io::Result<Request> {
        self.calls.borrow_mut().push("create");
        if self.fail_create {
            return Err(io::Error::other("create failed"));
        }
        let request = Request(self.calls.clone());
        self.calls.borrow_mut().push("set");
        if self.fail_set.get() {
            return Err(io::Error::other("set failed"));
        }
        Ok(request)
    }

    fn release_system_request(&mut self, _request: Request) -> io::Result<()> {
        self.calls.borrow_mut().push("clear");
        if self.fail_clear {
            return Err(io::Error::other("clear failed"));
        }
        Ok(())
    }
}
