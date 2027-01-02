//! Saved sign-ins for pages: offered when a login form is sent, listed
//! under the field (autofill.rs) when one comes back.
//!
//! The page script only reports: a password form was sent (what was in
//! it). Which site it was comes from the JavaScript context Chromium names
//! for the call, never from the page's word, so a page can't file a
//! password under another site or ask for one. Nothing is saved without
//! Save, nothing filled without a pick from the list, and a
//! fill goes only to the context of the site it was saved for. Kept in
//! profile/passwords.json, sealed with the profile's keychain key like the
//! rest of nus's sensitive state; never in incognito.
use serde::{Deserialize, Serialize};
use std::path::PathBuf;

/// Injected into every document: reports sent password forms and password
/// fields, and defines the fill (which page script can't replace).
pub const JS: &str = r#"(()=>{try{
if(window.__nusPw)return;Object.defineProperty(window,'__nusPw',{value:true});
const send=o=>{try{nusPassword(JSON.stringify(o))}catch(_){}};
// Form-associated controls can be siblings of the form or inside an open shadow root.
const current=()=>{let el=document.activeElement;while(el?.shadowRoot?.activeElement)el=el.shadowRoot.activeElement;return el};
const scope=el=>el.form||el.getRootNode();
const controls=s=>s.elements?[...s.elements]:[...s.querySelectorAll('input,select,textarea')].filter(i=>!i.form);
const visible=el=>el.getClientRects().length&&!el.matches(':disabled')&&getComputedStyle(el).visibility==='visible';
const fields=s=>controls(s).filter(i=>i.matches('input,select,textarea')&&visible(i));
const passwords=s=>fields(s).filter(i=>i.type==='password');
const tokens=i=>(i.getAttribute('autocomplete')||'').toLowerCase().split(/\s+/);
const candidate=i=>i.tagName==='INPUT'&&/^(text|email|tel)$/.test(i.type)&&!tokens(i).includes('one-time-code');
const userFor=pw=>{
 const inputs=fields(scope(pw)).filter(candidate);
 return inputs.find(i=>tokens(i).includes('username'))||
   inputs.filter(i=>i.compareDocumentPosition(pw)&Node.DOCUMENT_POSITION_FOLLOWING).pop()||null
};
const set=(el,v)=>{
 const proto=el.tagName==='TEXTAREA'?HTMLTextAreaElement.prototype:HTMLInputElement.prototype;
 Object.getOwnPropertyDescriptor(proto,'value').set.call(el,v);
 el.dispatchEvent(new Event('input',{bubbles:true,composed:true}));
 el.dispatchEvent(new Event('change',{bubbles:true}))
};
Object.defineProperty(window,'__nusFormFields',{value:Object.freeze({current,scope,fields,passwords,userFor,tokens,set})});
let last='';
const capture=s=>{
 if(!s)return;
 const all=passwords(s).filter(p=>p.value&&!tokens(p).includes('one-time-code'));if(!all.length)return;
 const fresh=all.filter(p=>tokens(p).includes('new-password'));
 if(fresh.length>1&&fresh[0].value!==fresh[fresh.length-1].value)return;
 const pw=fresh[0]||(all.length>1&&all[all.length-1].value===all[all.length-2].value?all[all.length-1]:all[0]);
 const u=userFor(all[0])||controls(s).find(i=>candidate(i)&&tokens(i).includes('username'));
 const user=u?u.value:'',key=user+'\n'+pw.value;if(key===last)return;last=key;
 send({kind:'sent',user,pass:pw.value})
};
addEventListener('submit',e=>capture(e.composedPath()[0]),true);
// Some single-page sign-in panels submit via a button without a form event.
// Do not treat a visibility toggle, a different form or mere navigation as sign-in.
addEventListener('click',e=>{
 const b=e.composedPath().find(i=>i.matches?.('button,input[type=submit],input[type=image],[role=button]'));
 if(!b)return;
 const label=[b.innerText,b.value,b.getAttribute('aria-label')].filter(Boolean).join(' ');
 if((b.form&&(b.type==='submit'||b.type==='image'))||/sign.?in|log.?in|sign.?up|register|continue|create account|save password/i.test(label))
   capture(scope(b))
},true);
addEventListener('keydown',e=>{
 const i=e.composedPath()[0];if(e.key==='Enter'&&!e.isComposing&&i?.tagName==='INPUT')capture(scope(i))
},true);
Object.defineProperty(window,'__nusFill',{value:(user,pass,token)=>{
 const a=window.__nusFocused?.(token);if(!a)return false;
 if(pass===null){if(!candidate(a)||!user)return false;set(a,user);return true}
 const pw=a.type==='password'?a:passwords(scope(a)).find(p=>userFor(p)===a);
 if(!pw||pw.readOnly||tokens(pw).includes('new-password'))return false;
 const u=userFor(pw);
 if(u&&user&&!u.readOnly&&u.value!==user)set(u,user);
 if(window.__nusFocused(token)!==a||!pw.isConnected||scope(pw)!==scope(a)||pw.type!=='password'||pw.readOnly||!visible(pw))return false;
 set(pw,pass);return true
}});
}catch(_){}})()"#;

#[derive(Clone, Serialize, Deserialize, PartialEq, Debug)]
pub struct Login {
    pub origin: String,
    pub user: String,
    pub pass: String,
    pub saved: u64,
    pub used: u64,
}

/// What a page reported, with the site Chromium says it came from.
#[derive(Clone, Debug)]
pub enum Report {
    Sent { origin: String, user: String, pass: String },
    /// A field autofill knows took focus (autofill.rs): its kind, the
    /// kinds beside it, where it is in CSS px and the page's pixel ratio,
    /// and what's typed so far.
    Focus { origin: String, context: i64, token: i64, field: String, kinds: Vec<String>, rect: [f32; 4], dpr: f32, value: String },
    /// That field lost focus, or the page moved under it.
    Away { context: i64 },
    /// A card or address form was sent (never its security code).
    Filled { origin: String, fields: std::collections::BTreeMap<String, String> },
}

fn path() -> PathBuf {
    std::env::current_dir().unwrap_or_default().join("profile/passwords.json")
}

pub fn load() -> Vec<Login> {
    if crate::private::enabled() {
        return Vec::new();
    }
    crate::protected_state::read_text(&path()).ok().and_then(|t| serde_json::from_str(&t).ok()).unwrap_or_default()
}

pub fn store(list: &[Login]) -> std::io::Result<()> {
    if crate::private::enabled() {
        return Ok(());
    }
    crate::protected_state::write_json(&path(), &list)
}

/// Sites a password may be saved for: https, or this machine.
pub fn savable(origin: &str) -> bool {
    let Ok(site) = url::Url::parse(origin) else { return false };
    if site.origin().ascii_serialization() != origin { return false; }
    site.scheme() == "https" || (site.scheme() == "http" && match site.host() {
        Some(url::Host::Domain("localhost")) => true,
        Some(url::Host::Ipv4(ip)) => ip.is_loopback(),
        Some(url::Host::Ipv6(ip)) => ip.is_loopback(),
        _ => false,
    })
}

/// Passwords ships as a standalone app starting with macOS 15.
pub fn has_passwords_app() -> bool {
    static AVAILABLE: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *AVAILABLE.get_or_init(|| cfg!(target_os = "macos") && std::path::Path::new("/System/Applications/Passwords.app").is_dir())
}

pub fn host(origin: &str) -> &str {
    origin.split("://").nth(1).unwrap_or(origin)
}

/// What to offer for a sent form: None when it's already saved as is.
pub fn offer(list: &[Login], origin: &str, user: &str, pass: &str) -> Option<bool> {
    match list.iter().find(|l| l.origin == origin && l.user == user) {
        Some(l) if l.pass == pass => None,
        Some(_) => Some(true),
        None => Some(false),
    }
}

/// Save or replace the sign-in for (origin, user).
pub fn upsert(list: &mut Vec<Login>, origin: &str, user: &str, pass: &str, now: u64) {
    if let Some(l) = list.iter_mut().find(|l| l.origin == origin && l.user == user) {
        l.pass = pass.into();
        l.saved = now;
    } else {
        list.push(Login { origin: origin.into(), user: user.into(), pass: pass.into(), saved: now, used: 0 });
    }
}

/// The sign-in to fill for a site: the one used most recently.
#[cfg(test)]
pub fn best<'a>(list: &'a [Login], origin: &str) -> Option<&'a Login> {
    list.iter().filter(|l| l.origin == origin).max_by_key(|l| l.used.max(l.saved))
}

/// The page-side fill call, with the values as JSON string literals.
pub fn fill_js(user: &str, pass: Option<&str>, token: i64) -> String {
    format!("window.__nusFill&&window.__nusFill({},{},{token})",
        serde_json::json!(user), serde_json::json!(pass))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn offers_save_then_update_then_nothing() {
        let mut list = Vec::new();
        assert_eq!(offer(&list, "https://a.test", "me", "one"), Some(false));
        upsert(&mut list, "https://a.test", "me", "one", 1);
        assert_eq!(offer(&list, "https://a.test", "me", "one"), None);
        assert_eq!(offer(&list, "https://a.test", "me", "two"), Some(true));
        upsert(&mut list, "https://a.test", "me", "two", 2);
        assert_eq!(list.len(), 1);
        assert_eq!(best(&list, "https://a.test").unwrap().pass, "two");
        assert!(best(&list, "https://b.test").is_none());
    }

    #[test]
    fn only_secure_sites_and_values_stay_quoted() {
        assert!(savable("https://a.test"));
        assert!(savable("http://localhost:3000"));
        assert!(!savable("http://a.test"));
        assert!(savable("http://[::1]:9000"));
        assert!(!savable("http://localhost.example"));
        assert!(!savable("http://127.0.0.1.example"));
        assert!(!savable("https://example.test/another"));
        assert_eq!(fill_js("a\"b", Some("c'</script>"), 8), r#"window.__nusFill&&window.__nusFill("a\"b","c'</script>",8)"#);
        assert_eq!(fill_js("user", None, 3), r#"window.__nusFill&&window.__nusFill("user",null,3)"#);
    }
}

/// What waits on the user's Save: in memory only, and only the latest.
#[derive(Default)]
pub struct Offers {
    pub save: Option<(String, String, String)>,
    /// A card (true) or address sent, to keep on Save (autofill.rs).
    pub wallet: Option<(bool, crate::autofill::Entry)>,
}

impl crate::app::App {
    /// Once a loop: what pages reported, as a Save or a Fill offer.
    pub(crate) fn tend_passwords(&mut self) {
        if crate::private::enabled() {
            return;
        }
        let mut reports = Vec::new();
        for tab in &self.tabs {
            for (right, pane) in std::iter::once((false, &tab.left)).chain(tab.right.as_ref().map(|p| (true, p))) {
                if let crate::app::Pane::Web(w) = pane {
                    let pending = std::mem::take(&mut w.tab.shared.borrow_mut().passwords);
                    if w.container == crate::containers::ASSISTANT || self.tabs.get(self.active).map(|t| t.id) != Some(tab.id)
                        || (tab.focus_right && tab.right.is_some()) != right {
                        continue;
                    }
                    reports.extend(pending.into_iter().map(|r| (tab.id, right, r)));
                }
            }
        }
        if reports.is_empty() {
            return;
        }
        use crate::toast::Act;
        use nus_render::text::icons;
        for (tab, right, report) in reports {
            match report {
                Report::Sent { origin, user, pass } => {
                    if !savable(&origin) {
                        continue;
                    }
                    let Some(update) = offer(&load(), &origin, &user, &pass) else { continue };
                    let who = if user.is_empty() { host(&origin).to_string() } else { format!("{user} · {}", host(&origin)) };
                    let words = if update { "Update Password?" } else { "Save Password?" };
                    self.passwords.save = Some((origin, user, pass));
                    self.toast(icons::LOCK_KEY, words, format!("{who} · kept in this profile, encrypted"), Some(Act::SavePassword));
                }
                other => self.autofill_report(tab, right, other),
            }
        }
    }

    pub(crate) fn save_offered_password(&mut self) {
        let Some((origin, user, pass)) = self.passwords.save.take() else { return };
        let mut list = load();
        upsert(&mut list, &origin, &user, &pass, crate::journal::now());
        match store(&list) {
            Ok(()) => self.toast(nus_render::text::icons::CHECK, "Password Saved", host(&origin).to_string(), None),
            Err(e) => self.toast_problem("Could Not Save Password", e.to_string(), None),
        }
    }

    /// An explicit handoff only. Do not send the site, account or field to Apple.
    pub(crate) fn open_passwords(&mut self) {
        if !has_passwords_app() || crate::private::enabled() || crate::background_check::enabled()
            || std::env::var_os("NUS_SHOT").is_some() { return; }
        if !nus_compat::command("/usr/bin/open").args(["-b", "com.apple.Passwords"]).status().is_ok_and(|status| status.success()) {
            self.toast_problem("Could Not Open Passwords", "Open Passwords from Applications.", None);
        }
    }

    /// Settings · Browser: asks first, with how many would go.
    pub(crate) fn ask_forget_passwords(&mut self) {
        let n = load().len();
        if n == 0 {
            self.toast(nus_render::text::icons::LOCK_KEY, "No Saved Passwords", "nothing to forget", None);
            return;
        }
        self.toast(nus_render::text::icons::WARNING, "Forget Passwords?", format!("{n} saved sign-in{} · this can't be undone", if n == 1 { "" } else { "s" }), Some(crate::toast::Act::ForgetPasswords));
    }

    pub(crate) fn forget_passwords(&mut self) {
        match store(&[]) {
            Ok(()) => self.toast(nus_render::text::icons::CHECK, "Passwords Forgotten", "none are kept in this profile now", None),
            Err(e) => self.toast_problem("Could Not Forget Passwords", e.to_string(), None),
        }
    }
}
