//! Real input-service probes. Inventory is not an IME acceptance result.
use super::*;
use windows::Win32::System::Com::{CoCreateInstance, CLSCTX_INPROC_SERVER};
use windows::Win32::UI::TextServices::*;

#[test]
#[ignore = "read-only TSF inventory on a private desktop"]
fn RealImeEnvironment() { unsafe {
    let _Apartment = Apartment::New().unwrap();
    let Profiles: ITfInputProcessorProfileMgr = CoCreateInstance(&CLSID_TF_InputProcessorProfiles, None, CLSCTX_INPROC_SERVER).unwrap();
    for Language in [0x411, 0x804, 0x412] {
        println!("[QckPad:IME] Language {Language:04x}");
        let Enumeration = Profiles.EnumProfiles(Language).unwrap();
        loop {
            let mut Profile = [TF_INPUTPROCESSORPROFILE::default()];
            let mut Fetched = 0;
            Enumeration.Next(&mut Profile, &mut Fetched).unwrap();
            if Fetched == 0 { break; }
            let Profile = &Profile[0];
            println!("[QckPad:IME] Type={} CLSID={:?} Profile={:?} Flags={:#x}", Profile.dwProfileType, Profile.clsid, Profile.guidProfile, Profile.dwFlags);
        }
    }
} }
