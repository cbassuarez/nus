//! An optional local import page. Reading a chosen export only prepares a
//! preview; applying it never launches commands, opens URLs or copies secrets.
use crate::{app::App, me::{CardHit, Step}};
use nus_render::{Scene, Rect, Style, text::icons};
use std::{path::Path, time::Instant};

pub const APPS: [(&str, u8); 12] = [("Arc",0),("Ghostty",1),("VS Code",2),("Dia",0),("Terminal",1),("Safari",0),("kitty",1),("Chrome",0),("WezTerm",1),("Alacritty",1),("Cursor",2),("Zed",2)];
pub struct Flow {
    pub at: Instant,
    pub phase: f32,
    pub focus: usize,
    pub source: usize,
    pub picker: Option<crate::pick::Picker>,
    pub pending: Option<std::sync::mpsc::Receiver<Result<Plan,String>>>,
    pub plan: Option<Plan>,
    pub message: String,
}
impl Default for Flow {fn default()->Self{Self{at:crate::clock::now(),phase:0.0,focus:0,source:0,picker:None,pending:None,plan:None,message:String::new()}}}
#[derive(Clone,Debug)]
pub enum Plan { Bookmarks(Vec<crate::folders::Item>), Theme(String) }
impl Plan {
    pub fn summary(&self) -> String {
        match self {
            Self::Bookmarks(v) if v.len() == 1 => "1 saved link → sidebar folder".into(),
            Self::Bookmarks(v) => format!("{} saved links → sidebar folder", v.len()),
            Self::Theme(_) => "One color theme → Look".into(),
        }
    }
}

fn entity(s: &str) -> std::borrow::Cow<'_, str> {
    use std::sync::LazyLock;
    if !s.contains('&') { return std::borrow::Cow::Borrowed(s); }
    static ENTITY: LazyLock<regex::Regex> = LazyLock::new(|| {
        regex::Regex::new(r"&(#x[0-9a-fA-F]+|#[0-9]+|amp|lt|gt|quot|apos);").unwrap()
    });
    ENTITY.replace_all(s, |c: &regex::Captures| match &c[1] {
        "amp" => "&".into(),
        "lt" => "<".into(),
        "gt" => ">".into(),
        "quot" => "\"".into(),
        "apos" => "'".into(),
        v => {
            let n = if let Some(h) = v.strip_prefix("#x") {
                u32::from_str_radix(h, 16).ok()
            } else {
                v.strip_prefix('#').and_then(|s| s.parse().ok())
            };
            n.and_then(char::from_u32).map(|c| c.to_string()).unwrap_or_else(|| c[0].into())
        }
    })
}

// Index by the same identity as a kept collection, but keep the first
// accepted address, title and export order for review and opening.
#[derive(Default)]
struct Bookmarks {
    items: Vec<crate::folders::Item>,
    seen: std::collections::HashSet<String>,
}
impl Bookmarks {
    fn add(&mut self, title: &str, raw: &str) -> Result<(), String> {
        let Ok(url) = url::Url::parse(raw) else { return Ok(()) };
        if !matches!(url.scheme(), "http" | "https") || !url.username().is_empty() || url.password().is_some() {
            return Ok(());
        }
        if url.as_str().len() > 16384 {
            return Err("A bookmark address exceeds the library's 16 KB limit.".into());
        }
        if !self.seen.insert(crate::keep::canon(url.as_str())) { return Ok(()); }
        if self.seen.len() >= 5000 {
            return Err("This export reaches the 5,000-link limit. Split it into smaller exports before importing.".into());
        }
        let detail = url.host_str().unwrap_or_default().trim_start_matches("www.").to_owned();
        let title: String = title.trim().chars().filter(|c| !c.is_control()).take(240).collect();
        let title = if title.is_empty() { url.as_str().chars().take(240).collect() } else { title };
        self.items.push(crate::folders::Item { title, url: url.into(), detail });
        Ok(())
    }

    fn json_links(&mut self, value: &serde_json::Value) -> Result<(), String> {
        // serde_json already bounds the nesting depth of the parsed document.
        match value {
            serde_json::Value::Object(m) => {
                if let Some(url) = m.get("url").and_then(|v| v.as_str()) {
                    let title = m.get("name").or_else(|| m.get("title")).and_then(|v| v.as_str()).unwrap_or("");
                    self.add(title, url)?;
                }
                for v in m.values().filter(|v| v.is_array() || v.is_object()) { self.json_links(v)?; }
            }
            serde_json::Value::Array(a) => for v in a { self.json_links(v)?; },
            _ => {}
        }
        Ok(())
    }
}

pub fn parse(source:usize,text:&str)->Result<Plan,String>{
    if text.len()>8*1024*1024{return Err("Choose an export smaller than 8 MB.".into());}
    let text = text.strip_prefix('\u{feff}').unwrap_or(text);
    let (name,kind)=APPS.get(source).copied().ok_or("Choose an application.")?;
    if kind==0 {
        use std::sync::LazyLock;
        let mut links = Bookmarks::default();
        if let Ok(value) = serde_json::from_str::<serde_json::Value>(text) {
            links.json_links(&value)?;
        } else {
            static LINKS: LazyLock<regex::Regex> = LazyLock::new(|| {
                regex::Regex::new(r#"(?is)<a\s+(?:[^>]*\s)?href\s*=\s*(?:"([^"]+)"|'([^']+)')[^>]*>(.*?)</a\s*>"#).unwrap()
            });
            static TAGS: LazyLock<regex::Regex> = LazyLock::new(|| regex::Regex::new(r"<[^>]*>").unwrap());
            for c in LINKS.captures_iter(text) {
                let address = c.get(1).or_else(|| c.get(2)).unwrap().as_str();
                let title = TAGS.replace_all(&c[3], "");
                links.add(&entity(&title), &entity(address))?;
            }
        }
        if links.items.is_empty(){return Err("No web bookmarks found. Choose a bookmarks HTML export or a Chromium Bookmarks JSON file.".into());}
        Ok(Plan::Bookmarks(links.items))
    }else{
        // Copy only recognized colors, never shell hooks, credentials or executable config.
        let theme=crate::theme_edit::parse_theme(name,text).ok_or("No supported color theme found. Choose a Ghostty, VS Code, Windows Terminal or base16 theme export. Other configuration is not imported.")?;
        let hex=|c:nus_render::Color|format!("#{:02x}{:02x}{:02x}",(c[0]*255.0).round() as u8,(c[1]*255.0).round() as u8,(c[2]*255.0).round() as u8);
        let mut out=String::new();
        if let Some(c)=theme.paper{out.push_str(&format!("background = {}\n",hex(c)));}
        if let Some(c)=theme.ink{out.push_str(&format!("foreground = {}\n",hex(c)));}
        if let Some(colors)=theme.ansi{for (i,c) in colors.into_iter().enumerate(){out.push_str(&format!("palette = {i}={}\n",hex(c)));}}
        if out.is_empty() { return Err("Choose a theme with a background or a complete palette.".into()); }
        Ok(Plan::Theme(out))
    }
}
fn read(source:usize,path:&Path)->Result<Plan,String>{
    use std::io::Read;
    let file=std::fs::File::open(path).map_err(|e|format!("Could not open export: {e}"))?;
    if !file.metadata().map_err(|e|e.to_string())?.is_file(){return Err("Choose a regular export file.".into());}
    let mut text=String::new();file.take(8*1024*1024+1).read_to_string(&mut text).map_err(|_|"Choose a UTF-8 text export, not a database or binary settings file.")?;
    parse(source,&text)
}

/// Match the library writer's deletion policy. A live personal record
/// wins over a tombstone for an equivalent spelling. Other containers
/// have their own identities and cannot hide a personal bookmark.
fn importable_links<'a>(
    items: &'a [crate::folders::Item],
    entries: &std::collections::BTreeMap<String, crate::library::Entry>,
) -> std::borrow::Cow<'a, [crate::folders::Item]> {
    use std::borrow::Cow;
    let personal = entries.values().filter(|e| e.container.is_none());
    let mut deleted: std::collections::HashSet<_> = personal.clone()
        .filter(|e| e.deleted).map(|e| crate::keep::canon(&e.source)).collect();
    if deleted.is_empty() { return Cow::Borrowed(items); }
    for e in personal.filter(|e| !e.deleted) {
        deleted.remove(&crate::keep::canon(&e.source));
        if deleted.is_empty() { return Cow::Borrowed(items); }
    }
    Cow::Owned(items.iter().filter(|i| !deleted.contains(&crate::keep::canon(&i.url))).cloned().collect())
}

fn bookmark_result(name: &str, added: usize, removed: usize) -> String {
    if removed > 0 {
        return format!("Added {added}. Skipped {removed} previously deleted {}.", if removed == 1 { "link" } else { "links" });
    }
    match added {
        0 => "No new links. All are already saved.".into(),
        1 => format!("Added 1 link to {name}."),
        n => format!("Added {n} links to {name}."),
    }
}

/// A review can outlive a pull or a save in another window. Read the
/// authoritative file under the profile write guard, never the window's old
/// snapshot. The file is also the recovery source for library filing.
fn import_bookmarks(
    path: &Path,
    name: &str,
    items: &[crate::folders::Item],
    folders: &mut Vec<crate::folders::Folder>,
    next_id: &mut u64,
) -> std::io::Result<usize> {
    use crate::folders::{Folder, Item, Kind};
    use std::{collections::HashSet, io};
    if items.is_empty() { return Ok(0); }
    #[derive(serde::Serialize, serde::Deserialize)]
    #[serde(deny_unknown_fields)]
    struct Saved {
        name: String,
        items: Vec<Item>,
        #[serde(default = "open_by_default")]
        open: bool,
    }
    fn open_by_default() -> bool { true }

    let mut saved: Vec<Saved> = match std::fs::read(path) {
        Ok(bytes) => serde_json::from_slice(&bytes).map_err(|_| {
            io::Error::new(io::ErrorKind::InvalidData, "Cannot read the current sidebar folders. The original was left intact.")
        })?,
        Err(e) if e.kind() == io::ErrorKind::NotFound => Vec::new(),
        Err(e) => return Err(e),
    };
    let target = saved.iter().position(|f| f.name == name).unwrap_or_else(|| {
        saved.push(Saved { name: name.into(), items: vec![], open: false });
        saved.len() - 1
    });
    let links = &mut saved[target].items;
    let before = links.len();
    if links.is_empty() {
        links.extend_from_slice(items);
    } else {
        // An exact repeat needs no URL parsing, serialization or file write.
        let present: HashSet<_> = links.iter().map(|i| i.url.as_str()).collect();
        let mut candidates = items.iter().filter(|i| !present.contains(i.url.as_str())).peekable();
        if candidates.peek().is_some() {
            let known: HashSet<_> = links.iter().map(|i| crate::keep::canon(&i.url)).collect();
            let new: Vec<_> = candidates.filter(|i| !known.contains(&crate::keep::canon(&i.url))).cloned().collect();
            links.extend(new);
        }
    }
    let added = links.len() - before;
    if added > 0 {
        crate::store::write_json(path, &saved)?;
    }

    // Publish only after a successful write. Keep live folders and stable
    // row IDs, including when this window learned about a previous import.
    let mut plain = saved.into_iter();
    folders.retain_mut(|f| {
        if f.kind != Kind::Plain { return true; }
        let Some(s) = plain.next() else { return false };
        (f.name, f.items, f.open) = (s.name, s.items, s.open);
        true
    });
    for s in plain {
        folders.push(Folder { id: *next_id, name: s.name, kind: Kind::Plain, items: s.items, open: s.open, note: String::new() });
        *next_id += 1;
    }
    Ok(added)
}

fn save_theme(dir: &Path, app: &str, text: &str, now: u64) -> std::io::Result<bool> {
    use std::fs;
    fs::create_dir_all(dir)?;
    let prefix = format!("{}-", app.replace(' ', "-"));
    for entry in fs::read_dir(dir)? {
        let entry = entry?;
        let file = entry.file_name();
        let file = file.to_string_lossy();
        if file.starts_with(&prefix) && file.ends_with(".theme") && entry.file_type()?.is_file()
            && entry.metadata()?.len() == text.len() as u64 && fs::read(entry.path())? == text.as_bytes()
        {
            return Ok(false);
        }
    }
    // Two different exports can be confirmed within the same clock second.
    let mut path = dir.join(format!("{prefix}{now}.theme"));
    let mut suffix = 2;
    while path.try_exists()? {
        path = dir.join(format!("{prefix}{now}-{suffix}.theme"));
        suffix += 1;
    }
    crate::store::write_atomic(&path, text.as_bytes())?;
    Ok(true)
}

impl App {
    pub(crate) fn import_access_tree(&mut self)->Option<accesskit::TreeUpdate>{
        use accesskit::{Action,Node,NodeId,Role,TreeId,TreeInfo,TreeUpdate};
        if !self.me_card.open||!matches!(self.me_card.step,Some(Step::Import|Step::ImportSources|Step::ImportReview)){return None;}
        self.access_map.clear();let mut children=Vec::new();let mut nodes=Vec::new();let mut focus=NodeId(1);
        for(i,(rect,hit))in self.me_card.hits.iter().enumerate(){let id=NodeId(100+i as u64);let mut n=Node::new(Role::Button);
            let name=match hit{CardHit::ImportOpen=>"Choose applications to import from".into(),CardHit::ImportSource(i)=>format!("{}{}",APPS[*i].0,if *i==self.me_card.import.source{" selected"}else{""}),CardHit::ImportPick=>"Choose export file".into(),CardHit::ImportApply=>"Import reviewed items".into(),CardHit::Next if self.me_card.first && self.me_card.import.message.is_empty()=>"Skip import".into(),CardHit::Next=>"Continue".into(),CardHit::Back=>"Back".into(),_=>"Close".into()};
            n.set_label(name);n.set_bounds(accesskit::Rect{x0:rect.x as f64,y0:rect.y as f64,x1:rect.right() as f64,y1:rect.bottom() as f64});n.add_action(Action::Click);n.add_action(Action::Focus);
            if (*hit==CardHit::ImportOpen&&self.me_card.import.focus==1)||matches!(hit,CardHit::ImportSource(i) if *i==self.me_card.import.source){focus=id;}
            self.access_map.insert(id.0,crate::access::Target::Import(*hit));children.push(id);nodes.push((id,n));
        }
        let mut root=Node::new(Role::Dialog);root.set_modal();root.set_label(format!("Import from another application. {} {}",self.me_card.import.plan.as_ref().map(Plan::summary).unwrap_or_default(),self.me_card.import.message));root.set_children(children);nodes.push((NodeId(1),root));
        Some(TreeUpdate{nodes,tree:Some(TreeInfo::new(NodeId(1))),tree_id:TreeId::ROOT,focus})
    }
    pub(crate) fn import_hit(&mut self,hit:CardHit){
        match hit {
            CardHit::ImportOpen=>{
                self.me_card.step=Some(Step::ImportSources);
                self.me_card.import.focus=0;
                self.me_card.import.message.clear();
            },
            CardHit::ImportSource(i)=>{if i<APPS.len()&&self.me_card.import.picker.is_none()&&self.me_card.import.pending.is_none(){self.me_card.import.source=i;self.me_card.import.focus=i;self.me_card.import.message.clear();}},
            CardHit::ImportPick=>{
                if self.me_card.import.picker.is_some()||self.me_card.import.pending.is_some(){return;}
                let name=APPS[self.me_card.import.source].0;
                match crate::pick::file(&self.window,&format!("Import from {name} · choose an export")) {Ok(p)=>{self.me_card.import.picker=Some(p);self.me_card.import.message="Choose an export file. Nothing is saved until you review it.".into();},Err(e)=>self.me_card.import.message=e}
            }
            CardHit::ImportApply=>self.apply_import(),
            _=>{}
        }
        self.dirty=true;
    }
    pub(crate) fn tend_import(&mut self){
        if let Some(result)=self.me_card.import.picker.as_mut().and_then(|p|p.poll()){
            self.me_card.import.picker=None;
            match result {Ok(Some(path))=>{let source=self.me_card.import.source;let(tx,rx)=std::sync::mpsc::channel();self.me_card.import.pending=Some(rx);std::thread::spawn(move||{let _=tx.send(read(source,&path));});},Ok(None)=>self.me_card.import.message.clear(),Err(e)=>self.me_card.import.message=e}
            self.dirty=true;
        }
        let result=self.me_card.import.pending.as_ref().and_then(|r|match r.try_recv(){Ok(v)=>Some(v),Err(std::sync::mpsc::TryRecvError::Empty)=>None,Err(_)=>Some(Err("Import preview stopped. Choose the export again.".into()))});
        if let Some(result)=result{self.me_card.import.pending=None;match result{Ok(plan)=>{self.me_card.import.plan=Some(plan);self.me_card.import.message.clear();self.me_card.step=Some(Step::ImportReview);},Err(e)=>self.me_card.import.message=e}self.dirty=true;}
        if self.me_card.open&&self.me_card.step==Some(Step::Import)&&!self.motion.reduced(){
            let now=crate::clock::now();let delta=now.duration_since(self.me_card.import.at).as_secs_f32();self.me_card.import.at=now;
            let hover=self.me_card.hits.iter().any(|(r,h)|*h==CardHit::ImportOpen&&r.contains(self.mouse.0,self.mouse.1));
            if !hover&&self.me_card.import.focus==0{let previous=self.me_card.import.phase;self.me_card.import.phase+=delta;let phase=self.me_card.import.phase;if phase%2.5>1.75||previous%2.5>1.75||(phase/2.5)as usize!=(previous/2.5)as usize{self.dirty=true;}}
        }else{self.me_card.import.at=crate::clock::now();}
    }
    fn apply_import(&mut self) {
        let Some(plan) = self.me_card.import.plan.as_ref() else { return };
        let _guard = match crate::syncui::try_profile_write() {
            Ok(guard) => guard,
            Err(message) => {
                self.me_card.import.message = message.into();
                self.dirty = true;
                return;
            }
        };
        let app = APPS[self.me_card.import.source].0;
        let result = match plan {
            Plan::Theme(text) => {
                save_theme(&crate::theme_edit::themes_dir(), app, text, crate::journal::now())
                    .map(|added| if added { format!("Imported. {}", plan.summary()) } else { "This theme is already in Look.".into() })
            }
            Plan::Bookmarks(items) => {
                if !self.library.is_loaded() {
                    // Never block a frame to read every library record.
                    self.library.ensure();
                    self.me_card.import.message = "Checking saved links. Try Import again in a moment.".into();
                    self.dirty = true;
                    return;
                }
                let name = format!("Imported from {app}");
                let links = importable_links(items, &self.library.entries);
                let removed = items.len() - links.len();
                import_bookmarks(Path::new("profile/folders.json"), &name, &links, &mut self.folders, &mut self.next_folder_id)
                    .map(|added| {
                        // Reconcile newly saved rows before deriving the next
                        // sidebar from the (still older) library collections.
                        self.folders_filed = false;
                        self.kept_side_seen = None;
                        bookmark_result(&name, added, removed)
                    })
            }
        };
        match result {
            Ok(message) => {
                self.me_card.import.message = message;
                self.me_card.import.plan = None;
                // A source index (0..12) is not an action index (0..2).
                self.me_card.import.focus = 0;
                self.me_card.step = Some(Step::Import);
            }
            Err(e) => self.me_card.import.message = format!("Could not save import: {e}"),
        }
        self.dirty = true;
    }
    pub(crate) fn draw_import_page(&mut self,scene:&mut Scene,bx:f32,mut y:f32,bw:f32,foot:f32){
        let step=self.me_card.step;let ui=self.ui();let dim=Style{color:self.theme.dim,..ui};let title=Style{font:self.f.serif,px:self.px(23.0),color:self.theme.ink,tracking:0.0};
        if step==Some(Step::Import){
            self.me_title(scene,title,bx,y+self.px(22.0),"Import from another app");y+=self.px(46.0);
            for line in crate::reader::wrap(&self.fonts,dim,"Bring bookmarks or a color theme. You can also import later in Settings.",bw){self.fonts.draw(scene,dim,bx,y,&line);y+=self.px(18.0);}
            y+=self.px(21.0);let st=Style{color:self.surface.signal,px:self.px(17.0),..ui};
            let lead=self.fonts.draw(scene,st,bx,y,"Import from");let rx=bx+lead+self.px(9.0);let width=(bw-lead-self.px(33.0)).min(self.px(144.0));let clip=Rect::new(rx,y-self.px(23.0),width,self.px(36.0));
            let time=self.me_card.import.phase;let period=2.5;let index=(time/period) as usize%APPS.len();
            let elapsed=if self.motion.reduced(){0.0}else{((time%period-1.75)/0.75).clamp(0.0,1.0)*crate::split_flap::duration(10)};
            let next=(index+1)%APPS.len();let scale=self.scale;
            let paper=crate::surface::mix(self.theme.paper,self.theme.ink,if self.theme.mode==nus_render::Mode::Paper{0.90}else{0.05});
            let ink=if self.theme.mode==nus_render::Mode::Paper{self.theme.paper}else{self.theme.ink};
            let icon=|i:usize|match APPS[i].1{0=>icons::GLOBE,1=>icons::TERMINAL,_=>icons::CODE};
            let ir=Rect::new(rx,clip.y+self.px(2.0),self.px(24.0),self.px(32.0));
            let st=Style{font:self.f.term,px:self.px(14.0),color:ink,tracking:0.0};
            let outer=scene.clip();scene.layer(Some(outer.map_or(clip,|r|r.intersect(&clip))));
            crate::split_flap::cell(&mut self.fonts,scene,st,ir,crate::split_flap::Face::Icon(icon(index)),crate::split_flap::Face::Icon(icon(next)),elapsed/crate::split_flap::TURN,paper,self.surface.signal,scale);
            let text_r=Rect::new(ir.right()+self.px(3.0),ir.y,(width-ir.w-self.px(3.0)).max(1.0),ir.h);
            let cw=(text_r.w/9.0).floor().max(1.0);
            let st=Style{px:st.px.min(((cw-self.px(2.0))/0.61).max(1.0)),..st};
            crate::split_flap::text(&mut self.fonts,scene,st,text_r,&APPS[index].0.to_uppercase(),&APPS[next].0.to_uppercase(),cw,elapsed-crate::split_flap::STAGGER,paper,self.surface.signal,scale);
            scene.layer(outer);self.fonts.draw(scene,Style{color:self.surface.signal,..ui},rx+width+self.px(5.0),y,"↗");
            let hit=Rect::new(bx,y-self.px(26.0),bw,self.px(42.0));self.me_card.hits.push((hit,CardHit::ImportOpen));
            if self.me_card.import.focus==1{scene.outline(hit,self.px(1.0),self.surface.signal);}
            self.fonts.draw(scene,dim,bx,y+self.px(36.0),"Choose an export to preview it first.");
            y+=self.px(58.0);
            let skip = self.me_card.first && self.me_card.import.message.is_empty();
            let width = self.me_button(scene,bx,foot,if skip { "SKIP IMPORT" } else { "CONTINUE" },true,CardHit::Next);
            if self.me_card.can_revisit_sync() {
                self.me_button(scene,bx+width+self.px(10.0),foot,"BACK",false,CardHit::Back);
            }
        }else if step==Some(Step::ImportSources){
            self.me_title(scene,self.ui_strong(),bx,y+self.px(12.0),"Where are you coming from?");y+=self.px(30.0);
            let cols=3;let cw=(bw-self.px(16.0))/cols as f32;
            for (i,(name,_)) in APPS.iter().enumerate(){let r=Rect::new(bx+(i%cols)as f32*(cw+self.px(8.0)),y+(i/cols)as f32*self.px(36.0),cw,self.px(29.0));let selected=i==self.me_card.import.source;
                scene.rect(r,if selected{crate::app::fade(self.surface.signal,0.1)}else{self.theme.paper});scene.outline(r,self.px(1.0),if selected{self.surface.signal}else{self.theme.tint});
                let st = if selected { self.ui_strong() } else { ui };
                let shown = self.fit(st, *name, r.w - self.px(12.0));
                self.fonts.draw(scene,st,r.x+(r.w-self.fonts.measure(st,&shown))*0.5,r.y+self.px(20.0),&shown);self.me_card.hits.push((r,CardHit::ImportSource(i)));}
            y+=self.px(158.0);
            let hint=if APPS[self.me_card.import.source].1==0{"Bookmarks HTML or Chromium Bookmarks JSON. Saved links go into a sidebar folder."}else{"Choose a Ghostty, VS Code, Windows Terminal or base16 theme. Only colors are imported."};
            if self.me_card.import.message.is_empty() {
                for line in crate::reader::wrap(&self.fonts,dim,hint,bw) {
                    if y > foot - self.px(34.0) { break; }
                    self.fonts.draw(scene,dim,bx,y,&line);
                    y+=self.px(18.0);
                }
            }
            let width=self.me_button(scene,bx,foot,"CHOOSE EXPORT",true,CardHit::ImportPick);
            self.me_button(scene,bx+width+self.px(10.0),foot,"BACK",false,CardHit::Back);
        }else{
            self.me_title(scene,title,bx,y+self.px(22.0),"Review your import");
            y+=self.px(49.0);
            if let Some(plan)=&self.me_card.import.plan{
                for line in crate::reader::wrap(&self.fonts,ui,&plan.summary(),bw){self.fonts.draw(scene,ui,bx,y,&line);y+=self.px(20.0);}
                if let Plan::Bookmarks(items) = plan {
                    for item in items.iter().take(4) {
                        if y + self.px(112.0) > foot { break; }
                        let text = self.fit(dim,format!("{} · {}",item.title,item.url),bw);
                        self.fonts.draw(scene,dim,bx,y+self.px(12.0),&text);
                        y += self.px(23.0);
                    }
                }
            }
            if self.me_card.import.message.is_empty() {
                y += self.px(14.0);
                for line in crate::reader::wrap(&self.fonts,dim,"Existing items stay. Duplicate links are skipped. Original files are unchanged.",bw) {
                    if y > foot - self.px(34.0) { break; }
                    self.fonts.draw(scene,dim,bx,y,&line);
                    y += self.px(18.0);
                }
            }
            let width=self.me_button(scene,bx,foot,"IMPORT",true,CardHit::ImportApply);
            self.me_button(scene,bx+width+self.px(10.0),foot,"BACK",false,CardHit::Back);
        }
        for line in crate::reader::wrap(&self.fonts,dim,&self.me_card.import.message,bw).into_iter().take(3){if y+self.px(16.0)>foot-self.px(34.0){break;}self.fonts.draw(scene,dim,bx,y+self.px(16.0),&line);y+=self.px(18.0);}
    }
}

#[cfg(test)]mod tests{use super::*;
    #[test]fn bookmarks_are_previewed_filtered_and_deduplicated(){let Plan::Bookmarks(v)=parse(0,r#"<A HREF="https://example.org/?a=1&amp;b=2">One &amp; two</A><a href="javascript:alert(1)">bad</a><a href="https://example.org/?a=1&amp;b=2">duplicate</a>"#).unwrap() else{panic!()};assert_eq!(v.len(),1);assert_eq!(v[0].title,"One & two");assert!(v[0].url.contains("&b=2"));assert_eq!(Plan::Bookmarks(v).summary(),"1 saved link → sidebar folder");}
    #[test]fn nested_json_and_credentials(){let Plan::Bookmarks(v)=parse(0,r#"{"roots":{"bar":{"children":[{"url":"https://user:secret@example.org","name":"secret"},{"url":"https://example.org","name":"safe"}]}}}"#).unwrap() else{panic!()};assert_eq!(v.len(),1);assert_eq!(v[0].title,"safe");}
    #[test]fn themes_copy_colors_only(){let Plan::Theme(v)=parse(1,"background = #112233\nforeground = #eeeeee\ncommand = curl secret\npassword=secret").unwrap() else{panic!()};assert!(!v.contains("secret"));assert!(!v.contains("command"));assert!(crate::theme_edit::parse_theme("test",&v).is_some());}
}

#[cfg(test)]
mod import_tests {
    use super::*;

    fn bookmarks(raw: &str) -> Vec<crate::folders::Item> {
        let Plan::Bookmarks(items) = parse(0, raw).unwrap() else { panic!() };
        items
    }

    #[test]
    fn review_matches_kept_link_identity_and_accepts_bom_and_quote_characters() {
        let html = r#"<A HREF="https://site.test/it's/?utm_source=a"><b>One</b> &amp; &#x32;</A>
            <A HREF='https://site.test/it&amp;two'>Other</A>
            <A HREF="https://www.site.test/it's">duplicate</A>
            <A DATA-HREF="https://site.test/wrong">not a bookmark</A>"#;
        let items = bookmarks(html);
        assert_eq!(items.len(), 2);
        assert_eq!(items[0].title, "One & 2");
        assert_eq!(items[0].url, "https://site.test/it's/?utm_source=a");
        assert_eq!(items[1].url, "https://site.test/it&two");
        let json = "\u{feff}{\"roots\":{\"children\":[{\"url\":\"https://site.test/\"}]}}";
        assert_eq!(bookmarks(json).len(), 1);
    }

    #[test]
    fn removed_links_do_not_report_success_or_create_empty_folders() {
        use crate::library::Entry;
        let rows = bookmarks("<a href='https://example.test/doc'>Doc</a>");
        let mut entries = std::collections::BTreeMap::new();
        entries.insert("removed".into(), Entry {
            source: "https://www.example.test/doc/?utm_source=x".into(), deleted: true, ..Default::default()
        });
        entries.insert("work".into(), Entry {
            source: rows[0].url.clone(), container: Some("work".into()), ..Default::default()
        });
        let allowed = importable_links(&rows, &entries);
        assert!(allowed.is_empty());
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("folders.json");
        let (mut folders, mut next) = (Vec::new(), 100);
        let added = import_bookmarks(&path, "Bookmarks", &allowed, &mut folders, &mut next).unwrap();
        assert_eq!(bookmark_result("Bookmarks", added, 1), "Added 0. Skipped 1 previously deleted link.");
        assert!(!path.exists() && folders.is_empty() && next == 100);
        entries.insert("live".into(), Entry { source: rows[0].url.clone(), ..Default::default() });
        assert_eq!(importable_links(&rows, &entries).as_ref(), rows.as_slice());
    }

    #[test]
    fn limits_count_only_distinct_accepted_bookmarks() {
        let mut text = String::new();
        for i in 0..4999 {
            text.push_str(&format!("<a href='https://site.test/{i}'>item</a>"));
        }
        text.push_str("<a href='https://site.test/0'>duplicate</a><a href='file:/tmp'>local</a>");
        assert_eq!(bookmarks(&text).len(), 4999);
        text.push_str("<a href='https://site.test/4999'>one too many</a>");
        assert!(parse(0, &text).unwrap_err().contains("5,000"));
        assert!(parse(0, &"x".repeat(8 * 1024 * 1024 + 1)).unwrap_err().contains("8 MB"));
    }

    #[test]
    fn import_merges_latest_disk_and_repeats_do_not_touch_the_file() {
        use crate::folders::{Folder, Kind};
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("folders.json");
        let rows = bookmarks("<a href='https://site.test/a'>A</a><a href='https://site.test/b'>B</a>");
        let mut next = 100;
        let mut folders = vec![Folder {
            id: 1, name: "Live".into(), open: true, kind: Kind::Ports, items: vec![], note: "Ready".into(),
        }];
        let name = "Imported from Arc";
        assert_eq!(import_bookmarks(&path, name, &rows, &mut folders, &mut next).unwrap(), 2);
        assert_eq!(next, 101);
        // A different window or initial sync saved more between review and apply.
        let remote = r#"[{"name":"Imported from Arc","items":[{"title":"My title","url":"https://www.site.test/a/"}],"open":true},
                         {"name":"New from sync","items":[],"open":false}]"#;
        std::fs::write(&path, remote).unwrap();
        assert_eq!(import_bookmarks(&path, name, &rows, &mut folders, &mut next).unwrap(), 1);
        assert_eq!(folders.len(), 3);
        assert_eq!(folders[0].note, "Ready");
        assert_eq!(folders[1].items.len(), 2);
        assert_eq!(folders[1].items[0].title, "My title");
        assert!(folders[1].open);
        assert_eq!(folders[2].name, "New from sync");
        let bytes = std::fs::read(&path).unwrap();
        let at = std::time::SystemTime::UNIX_EPOCH + std::time::Duration::from_secs(1_700_000_000);
        std::fs::File::options().write(true).open(&path).unwrap().set_modified(at).unwrap();
        assert_eq!(import_bookmarks(&path, name, &rows, &mut folders, &mut next).unwrap(), 0);
        assert_eq!(next, 102);
        assert_eq!(std::fs::read(&path).unwrap(), bytes);
        assert_eq!(std::fs::metadata(&path).unwrap().modified().unwrap(), at);
        std::fs::write(&path, "damaged").unwrap();
        assert!(import_bookmarks(&path, name, &rows, &mut folders, &mut next).is_err());
        assert_eq!(folders[1].items.len(), 2);
        assert_eq!(std::fs::read_to_string(&path).unwrap(), "damaged");
    }

    #[test]
    fn theme_repeat_and_same_second_collision_preserve_the_first_export() {
        let dir = tempfile::tempdir().unwrap();
        let a = "background = #112233\n";
        let b = "background = #334455\n";
        assert!(save_theme(dir.path(), "VS Code", a, 1).unwrap());
        assert!(save_theme(dir.path(), "VS Code", b, 1).unwrap());
        assert!(!save_theme(dir.path(), "VS Code", a, 2).unwrap());
        assert_eq!(std::fs::read_dir(dir.path()).unwrap().count(), 2);
        assert_eq!(std::fs::read_to_string(dir.path().join("VS-Code-1.theme")).unwrap(), a);
        assert_eq!(std::fs::read_to_string(dir.path().join("VS-Code-1-2.theme")).unwrap(), b);
        assert!(parse(1, "palette = 0=#123456").is_err());
        assert!(parse(2, r##"{"colors":{"terminal.ansiBlack":"#12345🟢"}}"##).is_err());
    }
}
