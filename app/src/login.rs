//! Opening Magpie when the person logs in. Always their own choice.
use crate::sys;
use crate::util::{log, on_main};
use objc2_service_management::{SMAppService, SMAppServiceStatus};

pub fn is_on() -> bool {
    sys::need("ServiceManagement") && unsafe { SMAppService::mainAppService().status() == SMAppServiceStatus::Enabled }
}

pub fn set(on: bool) {
    if !sys::need("ServiceManagement") {
        return;
    }
    let r = unsafe {
        let s = SMAppService::mainAppService();
        if on { s.registerAndReturnError() } else { s.unregisterAndReturnError() }
    };
    if let Err(e) = r {
        log(&format!("open at login: code {}", e.code()));
        on_main(|| crate::panels::flash("macOS did not accept that. Is Magpie in Applications?"));
    }
}
