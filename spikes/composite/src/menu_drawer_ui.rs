use super::{Anchor, Config, Density, Module, Signal};
use crate::agent_pings::{self, Ping, State as PingState};
use crate::app::{App, Action};
use nus_render::{Rect, Scene, Style};
use nus_render::text::icons;
use std::{sync::Arc,time::Instant};
use winit::{window::Window,event::{WindowEvent,ElementState,MouseButton,MouseScrollDelta},keyboard::{Key,NamedKey}};

// Use the same 24-unit grid and stroke weight as the window mark. Each
// silhouette stays distinct when a theme renders the whole drawer in one ink.
const DECLINE: (&str,&str) = ("nus-decline", r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24" fill="none" stroke="black" stroke-width="1.7">
    <circle cx="12" cy="12" r="9"/><path d="M5.6 5.6 18.4 18.4"/>
</svg>"#);
const ALLOW_ONCE: (&str,&str) = ("nus-window-once", r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24" fill="none" stroke="black" stroke-width="1.65" stroke-linecap="round" stroke-linejoin="round">
    <rect x="2" y="4" width="20" height="16" rx="2"/><path d="M2 8h20M8.5 13.8l2.4 2.4 4.7-4.8"/>
</svg>"#);
const ALLOW_SESSION: (&str,&str) = ("nus-window-session", r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24" fill="none" stroke="black" stroke-width="1.65" stroke-linecap="round" stroke-linejoin="round">
    <path d="M6 3h14a2 2 0 0 1 2 2v12"/><rect x="2" y="7" width="16" height="14" rx="2"/><path d="M6.5 13.8l2.4 2.4 4.7-4.8"/>
</svg>"#);

#[derive(Clone,Copy,Debug,PartialEq,Eq)]
pub enum Hit { Close, Main, Customize, Quit, Work(crate::hatch_work::Target), AllWork, Downloads, Download(crate::downloads::Hit), NewTab, Terminal, NewWindow, Search, AllowOnce(u64), AllowSession(u64), EndSession(u64), Decline(u64), DismissPing(u64) }
impl Hit {
    // A request can arrive or expire between an accessibility update and a
    // click. Never transfer an approval to the next occupant of its row.
    fn node_id(self, index: usize) -> accesskit::NodeId {
        let (id, kind) = match self {
            Self::AllowOnce(id) => (id, 0),
            Self::Decline(id) => (id, 1),
            Self::DismissPing(id) => (id, 2),
            Self::AllowSession(id) => (id, 3),
            Self::EndSession(id) => (id, 4),
            _ => return accesskit::NodeId(index as u64 + 10),
        };
        accesskit::NodeId(1 << 63 | id << 3 | kind)
    }
}
#[derive(Default)]
pub struct State {
    pub window:Option<Drawer>,pub request:bool,pub anchor:Option<Anchor>,
    reveal:Option<u64>,
    pub footer:Option<Rect>,pub dismissed:Option<Instant>,pub foreground:crate::hatch_native::Foreground,
    pub preview:Preview,
}
pub struct Drawer {
    pub window:Arc<Window>,pub target:nus_render::gpu::Target,pub scene:Scene,pub visible:bool,
    pub p:Paint,pub max_height:f32,pub monitor:(i32,i32,u32,u32),pub anchor:Anchor,pub shift:bool,pub focused:bool,
}
/// What one drawing of the drawer needs besides a scene: its targets, the
/// pointer, focus and scroll. The drawer window has one; Settings' live
/// preview has its own, so both draw the same drawer.
pub struct Paint {
    pub hits:Vec<(Rect,Hit,String,bool)>,pub pos:(f32,f32),pub focus:Option<usize>,
    pub scroll:f32,pub reach:f32,pub viewport:Rect,
    pressed:Option<Hit>,local_press:bool,notes:Vec<(Rect,String,Option<Hit>)>,tip:Option<(Rect,String)>,
    nodes:Vec<(Hit,accesskit::NodeId)>,next_node:usize,requests:Vec<(u64,Rect)>,selected:Option<u64>,
}
impl Default for Paint {
    fn default()->Self{
        Self{hits:Vec::new(),pos:(-1.0,-1.0),focus:None,scroll:0.0,reach:0.0,
            viewport:Rect::new(0.0,0.0,1.0,1.0),pressed:None,local_press:false,
            notes:Vec::new(),tip:None,nodes:Vec::new(),next_node:0,requests:Vec::new(),selected:None}
    }
}
impl Paint {
    fn pointer(&mut self, state: ElementState) -> Option<Hit> {
        let hit = self.hits.iter().rev().find(|(r,_,_,content)|
            r.contains(self.pos.0,self.pos.1) && (!content || self.viewport.contains(self.pos.0,self.pos.1))
        ).map(|(_,hit,_,_)| *hit);
        if state == ElementState::Pressed {
            self.local_press = true;
            self.pressed = hit;
            return None;
        }
        // A shorter live list can move Quit under a held click. A cancelled
        // press or one on a disabled control must also consume its release.
        if std::mem::take(&mut self.local_press) {
            return self.pressed.take().filter(|down| Some(*down)==hit);
        }
        // Dragging from the tray icon starts outside this window.
        hit.filter(|h|!matches!(h,Hit::AllowOnce(_) | Hit::AllowSession(_) | Hit::EndSession(_) | Hit::Decline(_) | Hit::DismissPing(_)))
    }
    // Node IDs and keyboard focus follow the action through a live insertion.
    // Never recycle a removed control's ID for a different action.
    fn sync_controls(&mut self) {
        if self.nodes.iter().map(|(h,_)|h).ne(self.hits.iter().map(|(_,h,_,_)|h)) {
            let mut previous=std::mem::take(&mut self.nodes);
            let focused=self.focus.and_then(|i|previous.get(i)).map(|(_,id)|*id);
            self.focus=None;
            for (_,hit,_,_) in &self.hits {
                let id=if let Some(j)=previous.iter().position(|(old,_)|old==hit) {
                    previous.remove(j).1
                } else {
                    self.next_node+=1;
                    hit.node_id(self.next_node)
                };
                if Some(id)==focused { self.focus=Some(self.nodes.len()); }
                self.nodes.push((*hit,id));
            }
            if self.pressed.is_some_and(|down|!self.nodes.iter().any(|(hit,_)|*hit==down)) { self.pressed=None; }
        }
        if self.focused_hit().is_none() { self.focus=None; }
    }
    fn focused_hit(&self)->Option<Hit> {
        let (r,hit,_,content)=self.hits.get(self.focus?)?;
        (!*content || r.y>=self.viewport.y && r.bottom()<=self.viewport.bottom()).then_some(*hit)
    }
    fn scroll_to(&mut self, value:f32) {
        let next=value.clamp(0.0,self.reach);
        if next!=self.scroll {
            self.pressed=None;
            self.focus=None;
            self.scroll=next;
        }
    }
    fn focus_button(&mut self, i:usize) {
        let (button,hit,_,content)=&self.hits[i];
        if *content {
            // Revealing just the buttons when tabbing upwards leaves the
            // reason above the viewport, disabling both approvals.
            let target=*match hit {
                Hit::Decline(id)|Hit::AllowOnce(id)|Hit::AllowSession(id) =>
                    self.requests.iter().find(|(request,r)|request==id && r.h<=self.viewport.h)
                        .map(|(_,r)|r).unwrap_or(button),
                _=>button,
            };
            if target.y<self.viewport.y { self.scroll_to(self.scroll+target.y-self.viewport.y); }
            else if target.bottom()>self.viewport.bottom() { self.scroll_to(self.scroll+target.bottom()-self.viewport.bottom()); }
        }
        self.focus=Some(i);
    }
    fn accessible_click(&self, target:accesskit::NodeId)->Option<Hit> {
        let i=self.nodes.iter().position(|(_,id)|*id==target)?;
        let (r,hit,_,content)=self.hits.get(i)?;
        (!*content || r.bottom()>self.viewport.y && r.y<self.viewport.bottom()).then_some(*hit)
    }
}
/// Settings' live preview: the drawer drawn offscreen, and its pointer.
pub struct Preview {pub paint:Paint,pub texture:Option<(wgpu::Texture,Arc<wgpu::BindGroup>,(u32,u32))>,pub tray:Option<(String,Arc<wgpu::BindGroup>)>,pub rect:Rect}
impl Default for Preview {fn default()->Self{Self{paint:Paint::default(),texture:None,tray:None,rect:Rect::new(0.0,0.0,0.0,0.0)}}}
struct PingCard { id: u64, state: PingState, status: String, lines: Vec<String> }
struct Layout { rows: Vec<Row>, content: f32, width: f32, height: f32, signal: Signal, selected_top:Option<f32> }
struct Row {label:String,detail:String,hit:Option<Hit>,icon:(&'static str,&'static str),height:f32,progress:Option<f32>,tile:bool,secondary:Option<(Hit,&'static str)>,ping:Option<PingCard>}
impl Row {
    fn title(label:&str)->Self{Self{label:label.into(),detail:String::new(),hit:None,icon:icons::TERMINAL,height:29.0,progress:None,tile:false,secondary:None,ping:None}}
    fn button(label:impl Into<String>,detail:impl Into<String>,hit:Hit,icon:(&'static str,&'static str),expanded:bool)->Self{Self{label:label.into(),detail:detail.into(),hit:Some(hit),icon,height:if expanded{60.0}else{34.0},progress:None,tile:false,secondary:None,ping:None}}
    fn ping(ping: &Ping, names: bool, expanded: bool) -> Self {
        use PingState::*;
        let status = match ping.state {
            Message => "Message".into(),
            Waiting => "Window request".into(),
            Allowed => "Using window".into(),
            Running => "Running".into(),
            Exited => ping.code.map_or_else(|| "Exited".into(), |n| format!("Exit {n}")),
            Denied => "Declined".into(),
            Expired => "Expired".into(),
        };
        let mut row = Self::title(if names { &ping.agent } else { "Agent" });
        row.icon = match ping.state { Message => icons::CHAT, Waiting => icons::APP_WINDOW, _ => icons::TERMINAL };
        row.detail = if names { ping.message.clone() } else if ping.state == Waiting {
            "Show task names in Settings to allow a window.".into()
        } else { String::new() };
        row.height = if expanded { 42.0 } else { 34.0 };
        if ping.state == Waiting { row.height += 42.0; }
        row.ping = Some(PingCard { id: ping.id, state: ping.state, status, lines: Vec::new() });
        row
    }
}
fn rows(config:&Config,work:&[crate::hatch_work::Item],downloads:&[crate::downloads::Download],pings:&[Ping],selected:Option<u64>)->Vec<Row>{
    let mut rows=Vec::new();
    for section in config.sections().into_iter().filter(|s|s.density!=Density::Hidden){
        let expanded=section.density==Density::Expanded;
        rows.push(Row::title(section.module.label()));
        match section.module {
            Module::Work=>{
                let mut visible: Vec<_> = pings.iter().filter(|p| config.recent || selected==Some(p.id) || agent_pings::session_allowed(p.id) || match p.state {
                    PingState::Denied | PingState::Expired => false,
                    PingState::Exited => p.code != Some(0),
                    _ => true,
                }).collect();
                visible.sort_by_key(|p| p.state != PingState::Waiting);
                rows.extend(visible.iter().map(|p| Row::ping(p, config.names, expanded)));
                let sessions=work.iter().filter(|i|i.target.window!=0);
                let count=sessions.clone().count()+pings.len();
                let items:Vec<_>=sessions.filter(|i|!matches!(i.status,crate::hatch_work::Status::Idle)&& (config.recent||(i.status!=crate::hatch_work::Status::Finished&&(i.status!=crate::hatch_work::Status::Failed||i.unread)))).collect();
                if items.is_empty()&&visible.is_empty(){let mut row=Row::title("No active work");row.height=34.0;rows.push(row);}
                for (n,item) in items.iter().take(4).enumerate(){
                    let title=if config.names{item.title.clone()}else{format!("Task {}",n+1)};
                    let detail=if expanded&&config.names{format!("{} · {}",item.status.label(),item.space)}else{item.status.label().into()};
                    let mut row=Row::button(title,detail,Hit::Work(item.target),if item.status.attention(){icons::WARNING}else{icons::TERMINAL},expanded);
                    row.progress=item.progress.map(|p|p as f32/100.0);rows.push(row);
                }
                rows.push(Row::button("All work",format!("{} item{}",count,if count==1{""}else{"s"}),Hit::AllWork,icons::OPEN_EXTERNAL,false));
            }
            Module::Downloads=>{
                let mut items:Vec<_>=downloads.iter().filter(|d|d.active()||config.recent).collect();items.sort_by_key(|d|!d.active());
                if items.is_empty(){let mut row=Row::title("No downloads");row.height=34.0;rows.push(row);}
                for (n,d) in items.iter().take(3).enumerate(){
                    let title=if config.names{d.name.clone()}else{format!("Download {}",n+1)};
                    let mut row=Row::button(title,d.status(),Hit::Downloads,icons::DOWNLOAD,expanded);
                    if expanded&&d.active(){row.progress=Some(if d.total>0{(d.received as f32/d.total as f32).clamp(0.0,1.0)}else{0.0});row.secondary=Some(if d.paused{(Hit::Download(crate::downloads::Hit::Resume(d.key)),"Resume")}else{(Hit::Download(crate::downloads::Hit::Pause(d.key)),"Pause")});}
                    if expanded&&d.done{row.secondary=Some((Hit::Download(crate::downloads::Hit::Reveal(d.key)),"Show"));}
                    rows.push(row);
                }
                rows.push(Row::button("All downloads","",Hit::Downloads,icons::OPEN_EXTERNAL,false));
            }
            Module::Shortcuts=>{
                for (label,hit,icon) in [("New tab",Hit::NewTab,icons::PLUS),("Terminal",Hit::Terminal,icons::TERMINAL),("New window",Hit::NewWindow,icons::SQUARES),("Search",Hit::Search,icons::SEARCH)]{
                    let mut row=Row::button(label,"",hit,icon,false);row.tile=expanded;row.height=if expanded{48.0}else{34.0};rows.push(row);
                }
            }
        }
    }
    if rows.is_empty(){rows.push(Row::title("Your drawer is empty"));rows.push(Row::button("Choose sections in Settings","",Hit::Customize,icons::SLIDERS,false));}
    rows
}

// Match the paint pass's per-row rounding, including fractional display
// scales. Rounding the final sum instead can clip controls in a long queue.
fn row_positions(rows:&[Row],scale:f32,selected:Option<u64>)->(f32,Option<f32>) {
    let px=|n:f32|(n*scale).round();
    let mut offset=0.0;
    let mut selected_top=None;
    let mut second=false;
    for row in rows {
        if row.ping.as_ref().is_some_and(|p|Some(p.id)==selected) { selected_top=Some(offset); }
        if !row.tile || !second {
            offset+=px(row.height)+px(if row.tile {6.0}else{4.0});
        }
        second=row.tile && !second;
    }
    (offset+px(12.0),selected_top)
}

#[cfg(test)] mod tests {
    use super::*;
    #[test] fn pings_are_inert_deduplicated_and_private() {
        use PingState::*;
        let ping = |id,state,code| Ping { id, state, code, agent:"Private agent".into(), message:"Private reason".into() };
        let pings = [ping(1,Exited,Some(9)),ping(2,Waiting,None),ping(3,Exited,Some(0))];
        let work: Vec<_> = pings.iter().map(|p|p.work(true)).collect();
        let mut config = Config { names:false, recent:false, ..Config::default() };
        let mixed=rows(&config,&work,&[],&pings,None);
        assert!(mixed.iter().all(|r|!r.label.contains("Private")&&!r.detail.contains("Private")));
        assert!(!mixed.iter().any(|r|matches!(r.hit,Some(Hit::Work(_)))));
        let cards:Vec<_>=mixed.iter().filter(|r|r.ping.is_some()).collect();
        assert_eq!(cards.len(),2);
        assert!(cards.iter().all(|r|r.hit.is_none()));
        assert_eq!(cards[0].ping.as_ref().unwrap().id,2);
        assert_eq!(cards[1].ping.as_ref().unwrap().status,"Exit 9");
        assert_eq!(Signal::collect(&work,&[]).include_pings(&pings).attention,2);
        let selected=rows(&config,&work,&[],&pings,Some(3));
        assert!(selected.iter().any(|r|r.ping.as_ref().is_some_and(|p|p.id==3) && r.label=="Agent"));
        config.set_density(Module::Work,Density::Hidden);
        assert!(rows(&config,&work,&[],&pings,Some(2)).iter().all(|r|r.ping.is_none()));
    }
    #[test] fn revealing_a_ping_uses_wrapped_row_heights_at_display_scale() {
        let mut cards:Vec<_>=(1..=10).rev().map(|id|Row::ping(&Ping{
            id,agent:"Agent".into(),message:"Check this window".into(),state:PingState::Waiting,code:None
        },true,false)).collect();
        for (i,row) in cards.iter_mut().enumerate() { row.height+=16.0*(1+i%3) as f32; }
        let (height,top)=row_positions(&cards,1.25,Some(1));
        // Nine preceding cards, three each with 1, 2 and 3 wrapped lines.
        assert_eq!(top,Some(3.0*(115.0+135.0+155.0+3.0*5.0)));
        assert_eq!(height,top.unwrap()+115.0+5.0+15.0);
        assert_eq!(row_positions(&cards,1.25,Some(99)).1,None);
    }
    #[test] fn allow_requires_the_same_button_and_request() {
        use ElementState::*;
        let r=Rect::new(0.0,0.0,24.0,24.0);
        let mut p=Paint { viewport:r, pos:(5.0,5.0), ..Paint::default() };
        p.hits.push((r,Hit::AllowOnce(1),String::new(),true));
        assert_eq!(p.pointer(Released),None);
        assert_eq!(p.pointer(Pressed),None);
        p.hits[0].1=Hit::AllowOnce(2);
        assert_eq!(p.pointer(Released),None);
        assert_eq!(p.pointer(Pressed),None);
        assert_eq!(p.pointer(Released),Some(Hit::AllowOnce(2)));
        assert_eq!(p.pointer(Released),None);
        assert_eq!(Hit::AllowOnce(1).node_id(0),Hit::AllowOnce(1).node_id(2));
        assert_ne!(Hit::AllowOnce(1).node_id(0),Hit::AllowOnce(2).node_id(0));
        assert_ne!(Hit::AllowOnce(1).node_id(0),Hit::Decline(1).node_id(0));
    }
    #[test] fn one_time_click_cannot_become_session_access() {
        use ElementState::*;
        let r=Rect::new(0.0,0.0,46.0,34.0);
        let mut p=Paint { viewport:r, pos:(23.0,17.0), ..Paint::default() };
        p.hits.push((r,Hit::AllowOnce(4),String::new(),true));
        assert_eq!(p.pointer(Pressed),None);
        p.hits[0].1=Hit::AllowSession(4);
        assert_eq!(p.pointer(Released),None);
        assert_eq!(p.pointer(Pressed),None);
        assert_eq!(p.pointer(Released),Some(Hit::AllowSession(4)));
        assert_eq!(p.pointer(Released),None);
        let actions=[Hit::Decline(4),Hit::AllowOnce(4),Hit::AllowSession(4),Hit::EndSession(4),Hit::DismissPing(4),Hit::AllowOnce(5)];
        let ids:std::collections::HashSet<_>=actions.iter().map(|h|h.node_id(0)).collect();
        assert_eq!(ids.len(),actions.len());
    }
    #[test] fn drawer_reflow_cannot_turn_a_held_click_into_quit() {
        use ElementState::*;
        let r=Rect::new(250.0,320.0,100.0,32.0);
        let mut p=Paint { viewport:r, pos:(300.0,340.0), ..Paint::default() };
        p.hits.push((r,Hit::Search,String::new(),true));
        p.pointer(Pressed);
        p.hits[0]=(r,Hit::Quit,String::new(),false);
        assert_eq!(p.pointer(Released),None);
        p.hits.clear(); // a disabled button has no hit
        p.pointer(Pressed);
        p.hits.push((r,Hit::Quit,String::new(),false));
        assert_eq!(p.pointer(Released),None);
        p.hits[0].1=Hit::Customize;
        assert_eq!(p.pointer(Released),Some(Hit::Customize),"tray drag still works");
    }
    #[test] fn live_updates_preserve_keyboard_and_accessibility_targets() {
        let r=Rect::new(0.0,0.0,90.0,32.0);
        let mut p=Paint { viewport:r, ..Paint::default() };
        let button=|hit|(r,hit,String::new(),false);
        p.hits=vec![button(Hit::DismissPing(7)),button(Hit::Customize),button(Hit::Quit)];
        p.sync_controls();
        p.focus_button(1);
        let customize=p.nodes[1].1;
        p.hits.remove(0); // index 1 now means Quit
        p.sync_controls();
        assert_eq!(p.focused_hit(),Some(Hit::Customize));
        assert_eq!(p.accessible_click(customize),Some(Hit::Customize));
        p.hits[0]=button(Hit::NewWindow);
        p.sync_controls();
        assert_eq!(p.focused_hit(),None);
        assert_eq!(p.accessible_click(customize),None);
    }
    #[test] fn scrolling_reveals_the_request_and_disarms_hidden_controls() {
        use ElementState::*;
        let mut p=Paint { viewport:Rect::new(0.0,80.0,350.0,180.0),scroll:160.0,reach:400.0,..Paint::default() };
        p.requests.push((3,Rect::new(0.0,10.0,350.0,110.0)));
        p.hits.push((Rect::new(80.0,86.0,60.0,34.0),Hit::Decline(3),String::new(),true));
        p.sync_controls();
        p.focus_button(0);
        assert_eq!(p.scroll,90.0,"bring the entire reason back into view");
        p.pos=(90.0,90.0);
        p.pointer(Pressed);
        p.scroll_to(300.0);
        assert_eq!(p.focused_hit(),None);
        p.hits[0].1=Hit::Terminal;
        assert_eq!(p.pointer(Released),None);
    }
    #[test] fn mixed_sections_keep_real_targets_but_hide_names(){
        let target=crate::hatch_work::Target{window:7,tab:9,right:true};
        let work=vec![crate::hatch_work::Item{target,title:"Private project".into(),command:"secret command".into(),space:"Private space".into(),cwd:"/secret".into(),status:crate::hatch_work::Status::Running,exit:None,progress:Some(37),unread:false}];
        let downloads=vec![crate::downloads::Download{key:8,name:"Private file.pdf".into(),live:true,received:50,total:100,..Default::default()}];
        let mut config=Config::default();config.names=false;
        let mixed=rows(&config,&work,&downloads,&[],None);
        assert!(mixed.iter().all(|r|!r.label.contains("Private")&&!r.detail.contains("Private")));
        assert!(mixed.iter().any(|r|r.hit==Some(Hit::Work(target))&&r.height==34.0));
        assert!(mixed.iter().any(|r|r.secondary==Some((Hit::Download(crate::downloads::Hit::Pause(8)),"Pause"))&&r.progress==Some(0.5)&&r.height==60.0));
        assert_eq!(mixed.iter().filter(|r|r.tile).count(),4);
        config.recent=false;
        let mut ended=work[0].clone();ended.status=crate::hatch_work::Status::Failed;
        assert!(!rows(&config,&[ended.clone()],&[],&[],None).iter().any(|r|r.hit==Some(Hit::Work(target))));
        ended.unread=true;
        assert!(rows(&config,&[ended.clone()],&[],&[],None).iter().any(|r|r.hit==Some(Hit::Work(target))));
        ended.status=crate::hatch_work::Status::Finished;
        assert!(!rows(&config,&[ended],&[],&[],None).iter().any(|r|r.hit==Some(Hit::Work(target))));
        config.set_density(Module::Downloads,Density::Hidden);
        assert!(!rows(&config,&work,&downloads,&[],None).iter().any(|r|r.hit==Some(Hit::Downloads)));
        for module in Module::ALL{config.set_density(module,Density::Hidden);}
        assert_eq!(rows(&config,&work,&downloads,&[],None)[1].hit,Some(Hit::Customize));
    }
}

impl App {
    pub(crate) fn toggle_menu_drawer(&mut self,anchor:Option<Anchor>){
        if self.menu_drawer.window.as_ref().is_some_and(|d|d.visible){self.hide_menu_drawer(true);return;}
        // Focus loss can arrive just before the status item's press event.
        if anchor.is_some()&&self.menu_drawer.dismissed.is_some_and(|t|crate::clock::since(t).as_millis()<180){return;}
        self.menu_drawer.reveal=None;
        self.open_menu_drawer(anchor);
    }
    /// Hatch selects a specific job. Defer scrolling until the drawer exists
    /// and its final width and wrapped reasons are known.
    pub(crate) fn reveal_ping(&mut self,id:u64,anchor:Option<Anchor>) {
        if !agent_pings::snapshot().iter().any(|p|p.id==id){return;}
        self.menu_drawer.reveal=Some(id);
        if self.menu_drawer.window.as_ref().is_some_and(|d|d.visible) {
            self.menu_drawer_frame();
        } else {
            self.open_menu_drawer(anchor);
        }
    }
    fn open_menu_drawer(&mut self,anchor:Option<Anchor>){
        self.menu_drawer.anchor=anchor;
        self.menu_drawer.foreground=crate::hatch_native::Foreground::capture();
        if self.menu_drawer.window.is_none(){self.menu_drawer.request=true;return;}
        self.show_menu_drawer();
    }
    pub(crate) fn menu_geometry(&self)->(Anchor,(i32,i32,u32,u32),f32){
        let anchor=self.menu_drawer.anchor;
        let monitor=anchor.and_then(|a|self.window.available_monitors().find(|m|{let p=m.position();let s=m.size();a.x>=p.x as f64&&a.y>=p.y as f64&&a.x<(p.x+s.width as i32)as f64&&a.y<(p.y+s.height as i32)as f64})).or_else(||self.window.current_monitor()).or_else(||self.window.primary_monitor());
        let (bounds,scale)=monitor.map(|m|{let p=m.position();let s=m.size();((p.x,p.y,s.width,s.height),m.scale_factor()as f32)}).unwrap_or(((0,0,1280,800),1.0));
        let a=anchor.unwrap_or(Anchor{x:(bounds.0+bounds.2 as i32-20)as f64,y:bounds.1 as f64+32.0*scale as f64,width:0,height:0});
        (a,bounds,scale)
    }
    pub(crate) fn menu_footer_anchor(&self)->Option<Anchor>{let r=self.menu_drawer.footer?;let p=self.window.inner_position().ok()?;Some(Anchor{x:p.x as f64+r.x as f64,y:p.y as f64+r.y as f64,width:r.w as u32,height:r.h as u32})}
    pub(crate) fn attach_menu_drawer(&mut self,window:Arc<Window>){
        crate::hatch_native::configure(&window);crate::macos::prepare_window(&window);
        let Ok(target)=self.gpu.target(window.clone())else{return;};let (anchor,monitor,scale)=self.menu_geometry();
        self.menu_drawer.window=Some(Drawer{window,target,scene:Scene::new(),visible:false,p:Paint::default(),max_height:(monitor.3 as f32/scale-80.0).clamp(160.0,720.0),monitor,anchor,shift:false,focused:false});
        self.show_menu_drawer();
    }
    fn show_menu_drawer(&mut self){
        let (anchor,monitor,scale)=self.menu_geometry();
        if let Some(d)=&mut self.menu_drawer.window{d.anchor=anchor;d.monitor=monitor;d.max_height=(monitor.3 as f32/scale-80.0).clamp(160.0,720.0);d.visible=true;d.p.scroll=0.0;d.p.focus=None;d.p.selected=None;d.p.pos=(-1.0,-1.0);d.p.pressed=None;d.p.local_press=false;d.focused=false;}
        self.menu_drawer_frame();
        if let Some(d)=&self.menu_drawer.window{if crate::hatch_native::interactive(){crate::background_check::show(&d.window);crate::background_check::focus(&d.window);}else{crate::hatch_native::show_passive(&d.window);}d.window.request_redraw();}
    }
    pub(crate) fn hide_menu_drawer(&mut self,restore:bool){
        self.menu_drawer.request=false;
        self.menu_drawer.reveal=None;
        if crate::hatch_native::can_hide(){if let Some(d)=&mut self.menu_drawer.window{d.visible=false;d.window.set_visible(false);}}else{self.menu_drawer.window=None;}
        if restore&&crate::hatch_native::interactive(){self.menu_drawer.foreground.restore();}
    }
    #[allow(clippy::too_many_arguments)]
    fn drawer_button(&mut self,scene:&mut Scene,p:&mut Paint,s:f32,r:Rect,label:&str,hit:Hit,content:bool,card:bool){
        if card{scene.rect(r,crate::surface::mix(self.theme.paper,self.theme.ink,0.04));scene.outline(r,s,self.theme.dim);}
        if r.contains(p.pos.0,p.pos.1)&&(!content||p.viewport.contains(p.pos.0,p.pos.1)){scene.rect(r,crate::surface::mix(self.theme.paper,self.theme.ink,0.09));}
        p.hits.push((r,hit,label.into(),content));
    }
    fn drawer_ping(&mut self,scene:&mut Scene,p:&mut Paint,scale:f32,r:Rect,row:&Row,card:&PingCard){
        use PingState::*;
        let px = |n:f32| (n*scale).round();
        let ink = self.theme.ink;
        let label = Style { font:self.f.ui, px:px(12.0), color:ink, tracking:0.0 };
        let small = Style { px:px(11.0), color:self.theme.dim, ..label };
        let waiting = card.state == Waiting;
        let granted = !waiting && agent_pings::session_allowed(card.id);
        let dismiss = !granted && matches!(card.state, Message | Exited | Denied | Expired);
        let status = if granted { format!("{} · Session access",card.status) } else { card.status.clone() };
        let description = format!("{}, {}, {}", row.label, status, row.detail);
        let x = r.x + px(30.0);
        let y = r.y + px(21.0);
        let right = r.right() - px(if dismiss || granted { 36.0 } else { 10.0 });
        let status_x = right - self.fonts.measure(small,&status);
        let title = self.fit(label,&row.label,status_x-x-px(12.0));
        scene.rect(r,crate::surface::mix(self.theme.paper,ink,0.04));
        if p.selected==Some(card.id) { scene.outline(r,scale,self.surface.signal); }
        self.fonts.draw_icon(scene,row.icon,px(14.0),r.x+px(8.0),y-px(12.0),if waiting { self.surface.signal } else { ink });
        self.fonts.draw(scene,label,x,y,&title);
        self.fonts.draw(scene,small,status_x,y,&status);
        for (i,line) in card.lines.iter().enumerate() {
            self.fonts.draw(scene,small,x,y+px(16.0*(i+1) as f32),line);
        }
        // Only the named buttons are targets. The message body stays inert.
        if dismiss || granted {
            // Keep the way to revoke access visible until the grant ends.
            let (hit,name,icon) = if granted {
                (Hit::EndSession(card.id),"End session access",icons::LOCK_KEY)
            } else {
                (Hit::DismissPing(card.id),"Dismiss",icons::CLOSE)
            };
            let b = Rect::new(r.right()-px(33.0),r.y+px(2.0),px(30.0),px(30.0));
            self.drawer_button(scene,p,scale,b,&format!("{name}, {description}"),hit,true,false);
            self.fonts.draw_icon(scene,icon,px(16.0),b.x+px(7.0),b.y+px(7.0),if granted { self.surface.signal } else { self.theme.dim });
            if b.contains(p.pos.0,p.pos.1) && p.viewport.contains(p.pos.0,p.pos.1) {
                p.tip=Some((b,name.into()));
            }
        } else if waiting {
            let review=Rect::new(r.x,r.y,r.w,r.h-px(8.0));
            p.requests.push((card.id,review));
            let blocked = if !self.behavior.menu_drawer.names { Some("Show task names first") }
                else if !agent_pings::can_allow() { Some("Window in use") }
                else if card.lines.is_empty() || self.fonts.measure(small,&row.detail)<=0.0 { Some("Missing reason") }
                else if review.y < p.viewport.y || review.bottom() > p.viewport.bottom() { Some("Scroll to review") }
                else { None };
            let session = blocked.or_else(|| (!agent_pings::has_session(card.id)).then_some("No session provided"));
            let actions = [
                (Hit::Decline(card.id), "Decline", DECLINE, None),
                (Hit::AllowOnce(card.id), "Allow once", ALLOW_ONCE, blocked),
                (Hit::AllowSession(card.id), "Allow this session", ALLOW_SESSION, session),
            ];
            for (i,(hit,name,icon,why)) in actions.into_iter().enumerate() {
                let cell=px(60.0).min((r.w/3.0).floor());
                let cx = r.x + r.w*0.5 + (i as f32 - 1.0)*cell;
                let b = Rect::new((cx-cell*0.5).round(),r.bottom()-px(42.0),cell,px(34.0));
                let hover = b.contains(p.pos.0,p.pos.1) && p.viewport.contains(p.pos.0,p.pos.1);
                let tip = why.map_or_else(|| name.to_string(), |why| format!("{name} · {why}"));
                let accessible = format!("{tip}, {description}");
                let color = if why.is_some() {
                    p.notes.push((b,accessible,Some(hit)));
                    crate::surface::mix(self.theme.paper,ink,0.32)
                } else {
                    scene.rect(b,self.theme.paper);
                    self.drawer_button(scene,p,scale,b,&accessible,hit,true,false);
                    ink
                };
                if hover { p.tip=Some((b,tip)); }
                let rule=crate::surface::mix(self.theme.paper,ink,0.22);
                scene.hline(b.x,b.y,b.w,scale,rule);
                scene.hline(b.x,b.bottom()-scale,b.w,scale,rule);
                scene.vline(b.x,b.y,b.h,scale,rule);
                if i==2 { scene.vline(b.right()-scale,b.y,b.h,scale,rule); }
                let down=hover && p.pressed==Some(hit) && why.is_none();
                if down {scene.rect(b,ink);}
                self.fonts.draw_icon(scene,icon,px(22.0),cx-px(11.0),b.y+px(6.0),
                    if down { self.theme.paper } else { color });
            }
        } else {
            p.notes.push((r,description,None));
        }
    }
    /// Logical window size, plus physical scroll offsets for the paint pass.
    fn drawer_layout(&self,max_w:f32,max_h:f32,scale:f32,selected:Option<u64>)->Layout{
        let downloads=crate::downloads::list();
        let pings=agent_pings::snapshot();
        let signal=Signal::collect(&self.hatch_state.work,&downloads).include_pings(&pings);
        let mut rows=rows(&self.behavior.menu_drawer,&self.hatch_state.work,&downloads,&pings,selected);
        let width=380.0f32.min(max_w);
        let small=Style{font:self.f.ui,px:(11.0*scale).round(),color:self.theme.dim,tracking:0.0};
        for row in &mut rows {
            let Some(card) = &mut row.ping else { continue };
            if row.detail.is_empty() { continue; }
            // Long agent names belong in the wrapped body, never clipped at
            // the point where a person is asked to grant a window.
            let label=Style{px:(12.0*scale).round(),..small};
            if card.state==PingState::Waiting && self.fonts.measure(label,&row.label)+self.fonts.measure(small,&card.status)>(width-78.0)*scale {
                row.detail=format!("{} · {}",row.label,row.detail);
                row.label="Agent".into();
            }
            // Wrap reasons before placing the controls, including long paths.
            let chars: Vec<_> = row.detail.chars().collect();
            let widths: Vec<_> = self.fonts.stops(small,&row.detail).windows(2).map(|s| s[1]-s[0]).collect();
            card.lines = crate::note_layout::wrap(&chars,&widths,(width-66.0)*scale,0.0)
                .into_iter().map(|(a,b)| chars[a..b].iter().collect()).collect();
            row.height += 16.0 * card.lines.len() as f32;
        }
        let (content,selected_top)=row_positions(&rows,scale,selected);
        let height=(content/scale+125.0).min(max_h).max(160.0);
        Layout{rows,content,width,height,signal,selected_top}
    }
    pub(crate) fn menu_drawer_frame(&mut self){
        let Some(mut d)=self.menu_drawer.window.take()else{return;};
        if !d.visible{self.menu_drawer.window=Some(d);return;}
        let scale=d.window.scale_factor()as f32;let px=|n:f32|(n*scale).round();
        let reveal=self.menu_drawer.reveal.take();
        if let Some(id)=reveal {
            d.p.selected=Some(id);
            d.p.focus=None;
            d.p.pressed=None;
        }
        let layout=self.drawer_layout(d.monitor.2 as f32/scale,d.max_height.min(d.monitor.3 as f32/scale),scale,d.p.selected);
        if reveal.is_some() { d.p.scroll=layout.selected_top.unwrap_or(0.0); }
        let size=(px(layout.width).max(1.0)as u32,px(layout.height).max(1.0)as u32);
        if d.target.size!=size{let _=d.window.request_inner_size(winit::dpi::PhysicalSize::new(size.0,size.1));d.target.resize(&self.gpu.device,size.0,size.1);}
        let pos=super::place(d.anchor,d.monitor,size,px(5.0)as i32);
        if !crate::hatch_native::wayland(){d.window.set_outer_position(winit::dpi::PhysicalPosition::new(pos.0,pos.1));}
        let mut scene=std::mem::take(&mut d.scene);
        self.paint_drawer(&mut scene,&mut d.p,layout,(size.0 as f32,size.1 as f32),scale);
        scene.finish();crate::app::upload_glyphs(&mut self.fonts, &self.gpu, &mut self.dirty);
        let paper=self.theme.paper;self.gpu.render(&mut d.target,&scene,paper);d.scene=scene;self.menu_drawer.window=Some(d);
    }
    /// The drawer, into `scene` at the origin, `size` physical px.
    fn paint_drawer(&mut self,scene:&mut Scene,p:&mut Paint,layout:Layout,size:(f32,f32),scale:f32){
        let px=|n:f32|(n*scale).round();let (w,h)=size;let mut column=0;
        let Layout{rows,content,signal,..}=layout;
        p.notes.clear();p.requests.clear();p.tip=None;
        let ink=self.theme.ink;let paper=self.theme.paper;
        let label=Style{font:self.f.ui,px:px(12.0),color:ink,tracking:0.0};let small=Style{px:px(11.0),color:self.theme.dim,..label};
        scene.clear();scene.layer(None);p.hits.clear();scene.rect(Rect::new(0.0,0.0,w,h),paper);scene.outline(Rect::new(0.0,0.0,w,h),px(1.0),ink);
        if let Some(bind)=self.desktop_icon(){scene.texture(Rect::new(px(13.0),px(15.0),px(26.0),px(26.0)),bind,None);}
        self.fonts.draw(scene,Style{font:self.f.wordmark,px:px(31.0),..label},px(49.0),px(38.0),"nus");
        let close=Rect::new(w-px(40.0),px(10.0),px(30.0),px(32.0));self.drawer_button(scene,p,scale,close,"Close drawer",Hit::Close,false,false);self.fonts.draw_icon(scene,icons::CLOSE,px(15.0),close.x+px(8.0),close.y+px(8.0),ink);
        let summary=self.fit(small,signal.text(),w-px(28.0));self.fonts.draw(scene,small,px(14.0),px(61.0),&summary);
        scene.hline(px(12.0),px(73.0),w-px(24.0),px(1.0),ink);
        p.viewport=Rect::new(px(8.0),px(79.0),w-px(16.0),h-px(125.0));p.reach=(content-p.viewport.h).max(0.0);p.scroll=p.scroll.clamp(0.0,p.reach);scene.layer(Some(p.viewport));
        let mut y=p.viewport.y+px(4.0)-p.scroll;
        for row in rows{
            let tile_width=(p.viewport.w-px(14.0))/2.0;
            let r=Rect::new(p.viewport.x+px(3.0)+if row.tile{column as f32*(tile_width+px(8.0))}else{0.0},y,if row.tile{tile_width}else{p.viewport.w-px(6.0)},px(row.height));
            if let Some(card)=&row.ping{
                self.drawer_ping(scene,p,scale,r,&row,card);
            }else if let Some(hit)=row.hit{
                let accessible=if row.detail.is_empty(){row.label.clone()}else{format!("{}, {}",row.label,row.detail)};
                self.drawer_button(scene,p,scale,r,&accessible,hit,true,row.tile||row.height>40.0);
                self.fonts.draw_icon(scene,row.icon,px(14.0),r.x+px(8.0),r.y+px(if row.height>40.0&&!row.tile{11.0}else{(row.height-14.0)/2.0}),if matches!(row.hit,Some(Hit::Work(_))){self.surface.signal}else{ink});
                let reserved=if row.secondary.is_some(){px(65.0)}else{px(8.0)};
                let title_width=if row.height<=40.0&&!row.detail.is_empty(){r.w*0.55-px(30.0)}else{r.w-px(38.0)-reserved};
                let title=self.fit(label,&row.label,title_width);let baseline=r.y+px(if row.height>40.0&&!row.tile{23.0}else{row.height/2.0+4.0});
                self.fonts.draw(scene,label,r.x+px(30.0),baseline,&title);
                if row.height>40.0&&!row.tile{let detail=self.fit(small,&row.detail,r.w-px(40.0)-reserved);self.fonts.draw(scene,small,r.x+px(30.0),r.y+px(42.0),&detail);}
                else if !row.tile&&!row.detail.is_empty(){let status=self.fit(small,&row.detail,r.w*0.35);let available=r.w-self.fonts.measure(label,&title)-px(46.0);if self.fonts.measure(small,&status)<=available{let x=r.right()-px(8.0)-self.fonts.measure(small,&status);self.fonts.draw(scene,small,x,baseline,&status);}}
                if let Some(progress)=row.progress.filter(|_|row.height>40.0){let bar=Rect::new(r.x+px(10.0),r.bottom()-px(6.0),r.w-px(20.0),px(2.0));scene.rect(bar,crate::surface::mix(paper,ink,0.12));scene.rect(Rect::new(bar.x,bar.y,bar.w*progress,bar.h),self.surface.signal);}
                if let Some((action,words))=row.secondary{let b=Rect::new(r.right()-px(64.0),r.y+px(10.0),px(58.0),px(34.0));self.drawer_button(scene,p,scale,b,&format!("{words} {}",row.label),action,true,true);self.fonts.draw(scene,small,b.x+px(8.0),b.y+px(22.0),words);}
            }else{self.fonts.draw(scene,Style{font:self.f.strong,..small},r.x+px(7.0),r.y+px(21.0),&row.label);}
            if row.tile{column=1-column;if column==0{y+=r.h+px(6.0);}}else{column=0;y+=r.h+px(4.0);}
        }
        scene.layer(None);let fy=h-px(39.0);scene.hline(px(12.0),fy-px(4.0),w-px(24.0),px(1.0),ink);
        let cell=(w-px(24.0))/3.0;
        for (i,(words,hit)) in [("Open nus",Hit::Main),("Customize",Hit::Customize),("Quit nus",Hit::Quit)].into_iter().enumerate(){let r=Rect::new(px(12.0)+i as f32*cell,fy,cell,px(31.0));self.drawer_button(scene,p,scale,r,words,hit,false,false);let x=r.x+(r.w-self.fonts.measure(small,words))/2.0;self.fonts.draw(scene,small,x,r.y+px(20.0),words);}
        if p.reach>0.0{let track=p.viewport.h;let thumb=(track*track/(track+p.reach)).max(px(18.0));scene.rect(Rect::new(w-px(5.0),p.viewport.y+(track-thumb)*p.scroll/p.reach,px(2.0),thumb),self.theme.dim);}
        p.sync_controls();
        if let Some((r,_,_,_))=p.focus.and_then(|i|p.hits.get(i)) {
            scene.outline(r.inset(scale),2.0*scale,self.surface.signal);
        }
        // The drawer's footer leaves room below the controls for a tooltip
        // without obscuring the agent or the reason for the request.
        if let Some((anchor,words))=&p.tip {
            let text=self.fit(label,words,w-px(32.0));
            let width=self.fonts.measure(label,&text)+px(16.0);
            let x=(anchor.x+(anchor.w-width)*0.5).round().clamp(px(6.0),(w-width-px(6.0)).max(px(6.0)));
            let tip=Rect::new(x,anchor.bottom().min(p.viewport.bottom())+px(5.0),width,px(24.0));
            scene.rect(Rect::new(tip.x+px(2.0),tip.y+px(2.0),tip.w,tip.h),ink);
            scene.rect(tip,paper);scene.outline(tip,scale,ink);
            self.fonts.draw(scene,label,tip.x+px(8.0),tip.y+px(16.0),&text);
        }
    }
    /// Settings' live preview's height at this scale, in physical px.
    pub(crate) fn drawer_preview_height(&self)->f32{(self.drawer_layout(380.0,560.0,self.scale,None).height*self.scale).round()+self.px(64.0)}
    /// Settings · Menu: the real drawer, drawn offscreen as the drawer
    /// window draws it, and beside it the real tray icon as it is now.
    pub(crate) fn draw_drawer_preview(&mut self,scene:&mut Scene,r:Rect){
        let scale=self.scale;let layout=self.drawer_layout(380.0,560.0,scale,None);
        let now=layout.signal;
        let size=(((layout.width*scale).round()as u32).max(1),((layout.height*scale).round()as u32).max(1));
        let at=Rect::new(r.x,r.y,size.0 as f32,size.1 as f32);
        let mut p=std::mem::take(&mut self.menu_drawer.preview.paint);
        p.pos=if at.contains(self.mouse.0,self.mouse.1){(self.mouse.0-at.x,self.mouse.1-at.y)}else{(-1.0,-1.0)};
        let mut own=Scene::new();self.paint_drawer(&mut own,&mut p,layout,(size.0 as f32,size.1 as f32),scale);own.finish();
        self.menu_drawer.preview.paint=p;self.menu_drawer.preview.rect=at;
        crate::app::upload_glyphs(&mut self.fonts, &self.gpu, &mut self.dirty);
        if self.menu_drawer.preview.texture.as_ref().is_none_or(|t|t.2!=size){
            let tex=self.gpu.offscreen_texture(size);let bind=(self.bind_texture)(&tex);self.menu_drawer.preview.texture=Some((tex,bind,size));
        }
        let paper=self.theme.paper;
        let Some((tex,bind,_))=self.menu_drawer.preview.texture.as_ref().map(|(t,b,s)|(t.clone(),b.clone(),*s))else{return;};
        self.gpu.render_into(&tex,&own,paper);
        scene.texture(at,bind,scene.clip());scene.layer(scene.clip());
        // The tray icon, as the menu bar shows it now and while work runs.
        let x=at.right()+self.px(28.0);
        if x+self.px(150.0)>r.right(){return;}
        let cfg=self.behavior.menu_drawer.clone();
        let busy=Signal{running:2,..Signal::default()};
        let cap=Style{font:self.f.ui,px:self.px(9.0),color:self.theme.dim,tracking:0.08};
        for (i,(words,state)) in [(format!("{} · NOW",crate::settings::tray_word().to_uppercase()),now),("WHILE TWO THINGS RUN".to_string(),busy)].into_iter().enumerate(){
            let y=at.y+i as f32*self.px(74.0);
            self.fonts.draw(scene,cap,x,y+self.px(10.0),&words);
            let bar=Rect::new(x,y+self.px(18.0),self.px(150.0),self.px(30.0));
            scene.rect(bar,crate::surface::mix(self.theme.paper,self.theme.ink,0.06));scene.outline(bar,self.px(1.0),crate::app::fade(self.theme.ink,0.25));
            if !cfg.enabled{self.fonts.draw(scene,Style{px:self.px(11.0),..cap},bar.x+self.px(10.0),bar.y+self.px(19.0),"off · no icon");continue;}
            let (bind,title)=self.tray_preview(state,&cfg);
            let s=self.px(18.0);scene.texture(Rect::new(bar.x+self.px(10.0),bar.y+(bar.h-s)/2.0,s,s),bind,scene.clip());scene.layer(scene.clip());
            if let Some(t)=title{self.fonts.draw(scene,Style{font:self.f.ui,px:self.px(12.0),color:self.theme.ink,tracking:0.0},bar.x+self.px(34.0),bar.y+self.px(19.0),&t);}
        }
    }
    /// The tray icon's own pixels for `state`, and the text macOS puts beside it.
    fn tray_preview(&mut self,state:Signal,cfg:&Config)->(Arc<wgpu::BindGroup>,Option<String>){
        let mac=cfg!(target_os="macos");
        let badge=crate::hatch_tray::badge(state,cfg.signal,mac);
        let title=if mac{match cfg.signal{super::SignalStyle::Dot=>None,super::SignalStyle::Count=>Some(state.count().to_string()),super::SignalStyle::Text=>Some(state.short())}}else{None};
        let key=format!("{:?}{:?}",badge,self.surface.signal);
        if let Some((k,b))=&self.menu_drawer.preview.tray{if *k==key{return (b.clone(),title);}}
        let size=36u32;let rgba=nus_render::dock_icon::tray(size,self.surface.signal,badge.as_deref());
        let bgra:Vec<u8>=rgba.as_chunks::<4>().0.iter().flat_map(|p|[p[2],p[1],p[0],p[3]]).collect();
        let tex=self.device.create_texture(&wgpu::TextureDescriptor{label:Some("tray preview"),size:wgpu::Extent3d{width:size,height:size,depth_or_array_layers:1},mip_level_count:1,sample_count:1,dimension:wgpu::TextureDimension::D2,format:wgpu::TextureFormat::Bgra8Unorm,usage:wgpu::TextureUsages::TEXTURE_BINDING|wgpu::TextureUsages::COPY_DST,view_formats:&[]});
        self.gpu.queue.write_texture(wgpu::TexelCopyTextureInfo{texture:&tex,mip_level:0,origin:wgpu::Origin3d::ZERO,aspect:wgpu::TextureAspect::All},&bgra,wgpu::TexelCopyBufferLayout{offset:0,bytes_per_row:Some(size*4),rows_per_image:Some(size)},wgpu::Extent3d{width:size,height:size,depth_or_array_layers:1});
        let b=(self.bind_texture)(&tex);self.menu_drawer.preview.tray=Some((key,b.clone()));(b,title)
    }
    // Invoked only for a matched press/release or an explicit accessibility
    // click on a current button. Return and Space use menu_drawer_action.
    fn menu_drawer_click(&mut self,hit:Hit){
        if let Hit::AllowOnce(id) | Hit::AllowSession(id)=hit {
            let cfg=&self.behavior.menu_drawer;
            if cfg.names && cfg.sections().iter().any(|s|s.module==Module::Work && s.density!=Density::Hidden) && agent_pings::can_allow() {
                if matches!(hit,Hit::AllowOnce(_)) {
                    agent_pings::decide(id,true);
                } else if agent_pings::has_session(id) {
                    agent_pings::allow_session(id);
                }
            }
            self.menu_drawer_frame();
        } else {
            self.menu_drawer_action(hit);
        }
    }
    fn menu_drawer_action(&mut self,hit:Hit){
        match hit{
            Hit::AllowOnce(_)|Hit::AllowSession(_)=>{},
            Hit::EndSession(id)=>{
                if agent_pings::session_allowed(id) { agent_pings::revoke_session(id); }
                self.menu_drawer_frame();
            },
            Hit::Decline(id)=>{agent_pings::decide(id,false);self.menu_drawer_frame();},
            Hit::DismissPing(id)=>{agent_pings::dismiss(id);self.menu_drawer_frame();},
            Hit::Close=>self.hide_menu_drawer(true),
            Hit::Download(action)=>{self.download_action(action);self.menu_drawer_frame();},
            Hit::Work(target)=>{self.hide_menu_drawer(false);let _=self.proxy.send_event(crate::UserEvent::MenuSelect(target));},
            Hit::AllWork=>{self.hide_menu_drawer(false);self.show_hatch_work();},
            Hit::Quit=>{let _=self.proxy.send_event(crate::UserEvent::HatchQuit);},
            other=>{self.hide_menu_drawer(false);self.hatch_state.main_hidden=false;crate::background_check::show(&self.window);crate::background_check::restore(&self.window);if crate::hatch_native::interactive(){crate::background_check::focus(&self.window);}match other{Hit::Customize=>self.run(Action::SettingsAt(crate::settings::SEC_MENU,None)),Hit::Downloads=>self.open_downloads(),Hit::NewTab=>self.open_start_page(false),Hit::Terminal=>self.new_tab(self.behavior.default_profile),Hit::NewWindow=>self.new_window_request=true,Hit::Search=>self.run(Action::OpenPalette(crate::app::PaletteMode::Go)),_=>{}}self.dirty=true;}
        }
    }
    pub(crate) fn menu_drawer_event(&mut self,event:WindowEvent){
        match event{
            WindowEvent::CloseRequested=>self.hide_menu_drawer(true),
            WindowEvent::Focused(true)=>{if let Some(d)=&mut self.menu_drawer.window{d.focused=true;}},
            // Native windows can emit an initial unfocused event before their first focus.
            WindowEvent::Focused(false)=>{if self.menu_drawer.window.as_ref().is_some_and(|d|d.visible&&d.focused){self.menu_drawer.dismissed=Some(crate::clock::now());self.hide_menu_drawer(false);}},
            WindowEvent::RedrawRequested|WindowEvent::Resized(_)|WindowEvent::ScaleFactorChanged{..}=>self.menu_drawer_frame(),
            WindowEvent::CursorMoved{position,..}=>{if let Some(d)=&mut self.menu_drawer.window{d.p.pos=(position.x as f32,position.y as f32);d.window.request_redraw();}},
            WindowEvent::CursorLeft{..}=>{if let Some(d)=&mut self.menu_drawer.window{d.p.pos=(-1.0,-1.0);d.p.pressed=None;d.window.request_redraw();}},
            WindowEvent::MouseInput{button:MouseButton::Left,state,..}=>{
                let Some(d)=self.menu_drawer.window.as_mut().filter(|d|d.visible) else {return};
                let hit=d.p.pointer(state);
                d.window.request_redraw();
                if let Some(hit)=hit{self.menu_drawer_click(hit);}
            },
            WindowEvent::MouseWheel{delta,..}=>{if let Some(d)=&mut self.menu_drawer.window{let dy=match delta{MouseScrollDelta::LineDelta(_,y)=>y*34.0*d.window.scale_factor()as f32,MouseScrollDelta::PixelDelta(p)=>p.y as f32};d.p.scroll_to(d.p.scroll-dy);d.window.request_redraw();}},
            WindowEvent::ModifiersChanged(m)=>{if let Some(d)=&mut self.menu_drawer.window{d.shift=m.state().shift_key();}},
            WindowEvent::KeyboardInput{event,..} if event.state==ElementState::Pressed=>{
                if !self.menu_drawer.window.as_ref().is_some_and(|d|d.visible){return;}
                if event.logical_key==Key::Named(NamedKey::Escape){self.hide_menu_drawer(true);return;}
                if matches!(event.logical_key,Key::Named(NamedKey::Enter|NamedKey::Space)){if let Some(hit)=self.menu_drawer.window.as_ref().and_then(|d|d.p.focused_hit()){self.menu_drawer_action(hit);}return;}
                if let Some(d)=&mut self.menu_drawer.window{
                    match event.logical_key{
                        Key::Named(NamedKey::Tab|NamedKey::ArrowDown|NamedKey::ArrowUp)=>{if !d.p.hits.is_empty(){let prev=event.logical_key==Key::Named(NamedKey::ArrowUp)||(event.logical_key==Key::Named(NamedKey::Tab)&&d.shift);let i=match d.p.focus{Some(i) if prev=>(i+d.p.hits.len()-1)%d.p.hits.len(),Some(i)=>(i+1)%d.p.hits.len(),None if prev=>d.p.hits.len()-1,None=>0};d.p.focus_button(i);}},
                        Key::Named(NamedKey::PageDown)=>d.p.scroll_to(d.p.scroll+d.p.viewport.h*0.8),
                        Key::Named(NamedKey::PageUp)=>d.p.scroll_to(d.p.scroll-d.p.viewport.h*0.8),
                        Key::Named(NamedKey::Home)=>d.p.scroll_to(0.0),
                        Key::Named(NamedKey::End)=>d.p.scroll_to(d.p.reach),_=>{}
                    }d.window.request_redraw();
                }
            },_=>{}
        }
    }
    pub(crate) fn menu_drawer_access_tree(&self)->accesskit::TreeUpdate{
        use accesskit::{Node,NodeId,Role,TreeInfo,TreeId,TreeUpdate,Action};let mut children=Vec::new();let mut nodes=Vec::new();let mut focus=NodeId(1);
        if let Some(d)=self.menu_drawer.window.as_ref().filter(|d|d.visible){
            for (n,(r,_,label,content)) in d.p.hits.iter().enumerate(){
                if *content&&(r.bottom()<=d.p.viewport.y||r.y>=d.p.viewport.bottom()){continue;}
                let id=d.p.nodes[n].1;
                let mut node=Node::new(Role::Button);node.set_label(label.clone());node.add_action(Action::Click);
                let (top,bottom)=if *content{(r.y.max(d.p.viewport.y),r.bottom().min(d.p.viewport.bottom()))}else{(r.y,r.bottom())};
                node.set_bounds(accesskit::Rect{x0:r.x as f64,y0:top as f64,x1:r.right()as f64,y1:bottom as f64});
                if d.p.focus==Some(n){focus=id;}nodes.push((id,node));children.push(id);
            }
            for (n,(r,label,disabled)) in d.p.notes.iter().enumerate(){
                if r.bottom()<=d.p.viewport.y||r.y>=d.p.viewport.bottom(){continue;}
                let (id,mut node)=if let Some(hit)=disabled {
                    let mut node=Node::new(Role::Button);node.set_label(label.clone());node.set_disabled();
                    (hit.node_id(n),node)
                } else {
                    let mut node=Node::new(Role::Label);node.set_value(label.clone());
                    (NodeId((1<<62)+n as u64),node)
                };
                node.set_bounds(accesskit::Rect{x0:r.x as f64,y0:r.y.max(d.p.viewport.y) as f64,x1:r.right()as f64,y1:r.bottom().min(d.p.viewport.bottom()) as f64});
                nodes.push((id,node));children.push(id);
            }
        }
        let mut root=Node::new(Role::Window);root.set_label("nus menu drawer");root.set_children(children);nodes.push((NodeId(1),root));TreeUpdate{nodes,tree:Some(TreeInfo::new(NodeId(1))),tree_id:TreeId::ROOT,focus}
    }
    pub(crate) fn menu_drawer_access_action(&mut self,request:accesskit::ActionRequest){
        if request.action!=accesskit::Action::Click { return; }
        let Some(d)=self.menu_drawer.window.as_ref().filter(|d|d.visible) else {return};
        let hit=d.p.accessible_click(request.target_node);
        if let Some(hit)=hit{self.menu_drawer_click(hit);}
    }
}
