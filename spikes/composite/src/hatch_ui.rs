use super::*;
use crate::hatch_work::Status;

pub(super) const ROW_HEIGHT: f32 = 64.0;

fn visible_rows(height: f32, scale: f32) -> usize {
    ((height - (146.0 * scale).round()) / (ROW_HEIGHT * scale).round()).floor().max(1.0) as usize
}

impl App {
    pub(crate) fn hatch_access_tree(&mut self) -> accesskit::TreeUpdate {
        use accesskit::{Action, Node, NodeId, Role, TreeId, TreeInfo, TreeUpdate};
        let mut nodes=Vec::new();let mut children=Vec::new();let mut focus=NodeId(1);self.hatch_state.access.clear();
        if let Some(h)=&self.hatch {
            for (n,(r,hit)) in h.hits.iter().enumerate() {
                let label=match hit {
                    Hit::Review(_, action) => action.label().into(),
                    Hit::Job(target)=>self.hatch_state.work.iter().find(|i|i.target==*target).map(|i|format!("{}, {}, {}",i.title,i.status.label(),i.detail())).unwrap_or_else(||"Session no longer available".into()),
                    Hit::Work=>"Ongoing work".into(),Hit::Terminal=>"Return to terminal".into(),Hit::New=>"New shell".into(),Hit::Land=>"Expand into nus".into(),Hit::Close=>"Hide Hatch".into(),Hit::Pin=>if h.pinned {"Unpin Hatch"} else {"Pin Hatch"}.into(),Hit::Previous=>"Previous session".into(),Hit::Next=>"Next session".into(),Hit::Main=>"Open nus window".into(),Hit::Quit=>"Quit nus".into(),_=>continue,
                };
                let id=match hit {
                    Hit::Review(target, action) => action.node_id(*target),
                    _ => NodeId(n as u64+10),
                };
                let mut node=Node::new(Role::Button);node.set_label(label);node.add_action(Action::Click);
                node.set_bounds(accesskit::Rect{x0:r.x as f64,y0:r.y as f64,x1:r.right() as f64,y1:r.bottom() as f64});
                self.hatch_state.access.insert(id.0,*hit);children.push(id);nodes.push((id,node));
                if let Hit::Job(target)=hit {if self.hatch_state.overview && self.hatch_state.work.get(self.hatch_state.selected).is_some_and(|i|i.target==*target){focus=id;}}
            }
        }
        if self.review_open() {
            let id = NodeId(900_000);
            let mut node = Node::new(Role::Label);
            node.set_label(self.hatch_state.review.visible_text.clone());
            children.push(id);
            nodes.push((id, node));
        }
        if !self.hatch_state.overview {
            if let Some(tab)=self.hatch_tab().map(|i|&self.tabs[i]) {
                for (right,pane) in std::iter::once((false,&tab.left)).chain(tab.right.as_ref().map(|p|(true,p))) {
                    let id=NodeId(1_000_000+u64::from(right));
                    let mut node=match pane {
                        Pane::Term(t)=>{let mut node=Node::new(Role::Terminal);node.set_label(format!("Terminal {}",t.title));node.set_value(crate::app::last_lines(&t.term,6).join("\n"));node},
                        Pane::Web(w)=>{let mut node=Node::new(Role::WebView);node.set_label(w.tab.shared.borrow().url.clone());node},
                        _=>Node::new(Role::Group),
                    };
                    let r=pane.rect();node.set_bounds(accesskit::Rect{x0:r.x as f64,y0:r.y as f64,x1:r.right() as f64,y1:r.bottom() as f64});
                    children.push(id);nodes.push((id,node));if right==tab.focus_right {focus=id;}
                }
            }
        }
        let mut root=Node::new(Role::Window);root.set_label("Hatch · ongoing work");root.set_children(children);nodes.push((NodeId(1),root));
        TreeUpdate{nodes,tree:Some(TreeInfo::new(NodeId(1))),tree_id:TreeId::ROOT,focus}
    }

    pub(crate) fn hatch_access_action(&mut self, request:accesskit::ActionRequest) {
        if self.hatch_accepts_input() && request.action==accesskit::Action::Click {if let Some(hit)=self.hatch_state.access.get(&request.target_node.0).copied(){self.hatch_click(hit);}}
    }

    pub(crate) fn show_hatch_work(&mut self) {
        self.hatch_state.review.open = false;
        self.hatch_state.overview = true;
        self.show_hatch();
    }

    pub(crate) fn open_hatch_target(&mut self, target: WorkTarget) -> bool {
        if target.window != u64::from(self.window.id()) { return false; }
        if target.is_managed() {
            if self.managed_target() != Some(target) { return false; }
            self.show_managed_review();
            return true;
        }
        let Some(i) = self.tabs.iter().position(|t| t.id == target.tab && t.peek.is_none()) else { return false; };
        if target.right && self.tabs[i].right.is_none() { return false; }
        for t in &mut self.tabs { t.hatch = false; }
        self.tabs[i].hatch = true;
        self.tabs[i].focus_right = target.right;
        let p = if target.right { self.tabs[i].right.as_mut().unwrap() } else { &mut self.tabs[i].left };
        if let Pane::Term(t) = p { t.waiting = false; }
        if self.active == i {
            if let Some(next) = self.tabs.iter().position(|t| !t.hatch) { self.activate(next); } else { self.open_home(); }
        }
        self.hatch_state.overview = false;
        self.layout();
        self.show_hatch();
        self.hatch_layout();
        self.apply_term_resizes(true);
        true
    }

    pub(crate) fn hatch_click(&mut self, hit: Hit) {
        match hit {
            Hit::Review(target, action) => self.hatch_review_click(target, action),
            Hit::Work => { self.hatch_state.review.open = false; self.hatch_state.overview = true; self.dirty = true; }
            Hit::Terminal => { self.hatch_state.overview = false; self.show_hatch(); }
            Hit::New => {
                if self.new_hatch_tab() {
                    self.hatch_state.overview = false;
                    self.show_hatch();
                }
            }
            Hit::Job(target) => { let _ = self.proxy.send_event(crate::UserEvent::HatchSelect(target)); }
            Hit::Previous | Hit::Next => {
                let current = self.hatch_tab().map(|i| WorkTarget {
                    window: u64::from(self.window.id()),
                    tab: self.tabs[i].id,
                    right: self.tabs[i].focus_right,
                });
                if let Some(target) = crate::hatch_work::adjacent_session(&self.hatch_state.work, current, hit == Hit::Next) {
                    let _ = self.proxy.send_event(crate::UserEvent::HatchSelect(target));
                }
            }
            Hit::Land => self.land(),
            Hit::Pin => self.toggle_pin(),
            Hit::Close => self.hide_hatch(),
            Hit::Main => { let _ = self.proxy.send_event(crate::UserEvent::HatchMain); }
            Hit::Quit => { let _ = self.proxy.send_event(crate::UserEvent::HatchQuit); }
            _ => {}
        }
        self.dirty = true;
    }

    pub(super) fn hatch_visible_rows(&self) -> usize {
        self.hatch.as_ref().map(|h| visible_rows(h.target.size.1 as f32, h.window.scale_factor() as f32)).unwrap_or(5)
    }

    pub(super) fn draw_hatch(&mut self, h: &mut Hatch) {
        self.hatch_caret_deadline.set(None);
        self.painting_hatch = true;
        let scale = h.window.scale_factor() as f32;
        let px = |n:f32| (n*scale).round();
        let (w, height) = (h.target.size.0 as f32, h.target.size.1 as f32);
        let ink = self.theme.ink; let paper = self.theme.paper; let dim = self.theme.dim;
        let edge = px(if h.look == HatchLook::Card {16.0} else {2.0});
        let label = Style {font:self.f.ui,px:px(12.0),color:ink,tracking:0.0};
        let muted = Style {color:dim,..label};
        h.scene.clear(); h.scene.layer(None); h.hits.clear();
        h.scene.rect(Rect::new(0.0,0.0,w,height),paper);
        h.scene.push(nus_render::Instance::stroke(Rect::new(0.0,0.0,w,height),0.0,px(2.0),ink,None,0.0));
        let word = Style{font:self.f.wordmark,px:px(25.0),color:ink,tracking:0.0};
        self.fonts.draw(&mut h.scene,word,edge+px(14.0),px(32.0),"hatch");
        let summary = crate::hatch_work::summary(&self.hatch_state.work);
        let summary = self.fit(muted,&summary,(w-px(400.0)).max(0.0));
        if w > px(620.0) { self.fonts.draw(&mut h.scene,muted,px(112.0),px(30.0),&summary); }
        let mut right = w-edge-px(10.0);
        for (text,hit) in [("HIDE",Hit::Close),(if h.pinned {"PINNED"} else {"PIN"},Hit::Pin),(if w<px(420.0) {"↑"} else {"EXPAND"},Hit::Land)] {
            if hit == Hit::Land && (self.review_open() || self.hatch_tab().is_none()) { continue; }
            let width = self.fonts.measure(label,text)+px(18.0);
            right -= width;
            let rect = Rect::new(right,px(8.0),width-px(3.0),px(30.0));
            if rect.contains(h.pos.0,h.pos.1) {h.scene.rect(rect,crate::surface::mix(paper,ink,0.08));}
            self.fonts.draw(&mut h.scene,label,right+px(6.0),px(29.0),text);
            h.hits.push((rect,hit));
        }
        h.scene.hline(edge,px(44.0),w-edge*2.0,px(1.0),ink);
        let sessions = self.hatch_state.work.iter().filter(|i| i.target.is_terminal()).count();
        let mut x = edge+px(8.0);
        for (text,hit,on) in [("WORK",Hit::Work,self.hatch_state.overview),("TERMINAL",Hit::Terminal,!self.hatch_state.overview),("+ SHELL",Hit::New,false),("‹",Hit::Previous,false),("›",Hit::Next,false)] {
            if matches!(hit, Hit::Previous | Hit::Next) && sessions < 2 { continue; }
            let width = self.fonts.measure(label,text)+px(20.0);
            let r=Rect::new(x,px(45.0),width,px(35.0));
            if on { h.scene.rect(Rect::new(x,px(77.0),width,px(3.0)),self.surface.signal); }
            self.fonts.draw(&mut h.scene,if on {label} else {muted},x+px(8.0),px(67.0),text);
            h.hits.push((r,hit)); x+=width;
        }
        h.scene.hline(edge,px(81.0),w-edge*2.0,px(1.0),crate::surface::mix(paper,ink,0.2));
        if self.review_open() {
            self.draw_hatch_review(h, edge, label);
        } else if self.hatch_state.overview {
            let row_h = px(ROW_HEIGHT);
            let available = visible_rows(height, scale);
            // Status changes can reorder the selected item between frames.
            self.hatch_state.reveal_selection(available);
            if self.hatch_state.work.is_empty() {
                self.fonts.draw(&mut h.scene,Style{font:self.f.wordmark,px:px(26.0),..label},edge+px(22.0),px(137.0),"Your work will appear here.");
                let text=self.fit(muted,"Open a shell to get started. Running commands and attention stay one shortcut away.",w-edge*2.0-px(44.0));
                self.fonts.draw(&mut h.scene,muted,edge+px(22.0),px(169.0),&text);
            }
            for (n,item) in self.hatch_state.work.iter().enumerate().skip(self.hatch_state.scroll).take(available) {
                let y=px(88.0)+(n-self.hatch_state.scroll) as f32*row_h;
                let r=Rect::new(edge+px(8.0),y,w-edge*2.0-px(16.0),row_h);
                if n==self.hatch_state.selected || r.contains(h.pos.0,h.pos.1) {h.scene.rect(r,crate::surface::mix(paper,ink,0.06));}
                let status=match item.progress {Some(p)=>format!("{} {p}%",item.status.label()),None=>item.status.label().into()};
                let status_w=self.fonts.measure(muted,&status);
                let title_w=(r.w-status_w-px(50.0)).max(px(40.0));
                let title=self.fit(label,&item.title,title_w);
                let color=if item.status==Status::Failed { nus_render::theme::signal::RED } else { self.surface.signal };
                h.scene.rect(Rect::new(r.x+px(10.0),y+px(18.0),px(6.0),px(6.0)),color);
                self.fonts.draw(&mut h.scene,label,r.x+px(26.0),y+px(25.0),&title);
                self.fonts.draw(&mut h.scene,muted,r.right()-status_w-px(8.0),y+px(25.0),&status);
                let detail=self.fit(muted,item.detail(),r.w-px(34.0));
                self.fonts.draw(&mut h.scene,muted,r.x+px(26.0),y+px(47.0),&detail);
                h.scene.hline(r.x,y+row_h-px(1.0),r.w,px(1.0),crate::surface::mix(paper,ink,0.15));
                h.hits.push((r,Hit::Job(item.target)));
            }
        } else if let Some(i)=self.hatch_tab() {
            let saved=(self.active,self.mouse,self.scale);
            self.active=i;self.mouse=h.pos;self.scale=scale;
            let name=self.tab_label(i);let look=self.tabs[i].look.clone();
            let mut tabs=std::mem::take(&mut self.tabs);
            let tab=&mut tabs[i];let split=tab.right.is_some();
            self.draw_pane(&mut h.scene,&mut tab.left,&name,h.focused&&!tab.focus_right,&look,split);
            if let Some(p)=tab.right.as_mut(){ self.draw_pane(&mut h.scene,p,&name,h.focused&&tab.focus_right,&look,true); }
            self.tabs=tabs;self.active=saved.0;self.mouse=saved.1;self.scale=saved.2;
        }
        h.scene.layer(None);
        let foot=height-px(32.0);
        h.scene.hline(edge,foot,w-edge*2.0,px(1.0),crate::surface::mix(paper,ink,0.2));
        let hint = match &h.notice {
            Some((message, at)) if crate::clock::since(*at).as_secs() < 4 => message.clone(),
            _ if self.review_open() => self.hatch_state.review.hint(),
            _ if self.hatch_state.overview => match self.hatch_state.work.get(self.hatch_state.selected) {
                Some(item) if item.target.window == 0 => "↑ ↓ select · Enter opens the drawer",
                Some(item) if item.target.is_managed() => "↑ ↓ select · Enter reviews assistant work",
                Some(_) => "↑ ↓ select · Enter opens the session",
                None => "+ Shell starts a terminal",
            }.into(),
            _ => self.hatch_tab().map(|i| self.tabs[i].title()).unwrap_or_default(),
        };
        let hint=self.fit(muted,&hint,(w-px(180.0)).max(0.0));
        self.fonts.draw(&mut h.scene,muted,edge+px(14.0),foot+px(20.0),&hint);
        for (text,hit,offset) in [("NUS",Hit::Main,100.0),("QUIT",Hit::Quit,48.0)] {
            let x=w-edge-px(offset);self.fonts.draw(&mut h.scene,muted,x,foot+px(20.0),text);
            h.hits.push((Rect::new(x-px(5.0),foot,px(44.0),px(26.0)),hit));
        }
        // The lip runs along the edge facing away from where it comes in: a drawer's inner side.
        let (lip,grab)=match h.side {
            Some(Side::Right)=>(Rect::new(0.0,0.0,px(6.0),height),Rect::new(0.0,0.0,px(10.0),height)),
            Some(Side::Left)=>(Rect::new(w-px(6.0),0.0,px(6.0),height),Rect::new(w-px(10.0),0.0,px(10.0),height)),
            None=>(Rect::new(0.0,height-px(6.0),w,px(6.0)),Rect::new(0.0,height-px(10.0),w,px(10.0))),
        };
        h.scene.rect(lip,self.surface.signal);h.hits.push((grab,Hit::Lip));
        if h.look==HatchLook::Card { h.hits.push((Rect::new(0.0,0.0,right,px(43.0)),Hit::Frame)); }
        h.scene.finish();
        self.painting_hatch = false;
        let reveal=h.slide.value();
        if let Some(notch)=h.notch {
            let width=notch.width as f32+(w-notch.width as f32)*reveal;
            h.scene.clip_all(Rect::new((w-width)/2.0,0.0,width,height*reveal));
        } else if let Some(side)=h.side {
            // A drawer comes out of its edge in place: the window never moves onto a neighbouring monitor.
            let width=(w*reveal).round();
            h.scene.clip_all(Rect::new(if side==Side::Right {w-width} else {0.0},0.0,width,height));
        }
        let clear=if h.notch.is_some() || h.side.is_some() && h.target.translucent() {[0.0;4]} else {paper};
        crate::app::upload_glyphs(&mut self.fonts, &self.gpu, &mut self.dirty);
        self.gpu.render(&mut h.target,&h.scene,clear);
    }

    pub(crate) fn attach_hatch_overlay(&mut self, window:Arc<Window>, badge:bool) {
        crate::hatch_native::configure(&window);
        crate::macos::prepare_window(&window);
        let Ok(target)=self.gpu.target(window.clone()) else {return;};
        let overlay=Overlay{window,target,scene:Scene::new(),visible:false,text:String::new(),position:None};
        if badge {self.hatch_state.badge=Some(overlay);} else {self.hatch_state.shade=Some(overlay);self.hatch_shade();}
    }

    pub(crate) fn hatch_shade(&mut self) {
        // Behind either shape: the sheet as much as the card.
        let show=self.behavior.hatch_dim && self.hatch.as_ref().is_some_and(|h|h.visible&&!h.hiding);
        let (_,_,(x,y,w,h,_))=self.hatch_geometry();
        let Some(shade)=&mut self.hatch_state.shade else {return;};
        // A compositor without alpha would show the shade as solid black.
        if show && !shade.target.translucent() {
            tracing::warn!("hatch: this display can't draw a see-through backdrop; not dimming");
            return;
        }
        let was=shade.visible;
        if show {
            shade.window.set_outer_position(winit::dpi::PhysicalPosition::new(x,y));
            let _=shade.window.request_inner_size(winit::dpi::PhysicalSize::new(w,h));
            shade.target.resize(&self.gpu.device,w,h);
            shade.scene.clear();shade.scene.finish();
            self.gpu.render(&mut shade.target,&shade.scene,[0.0,0.0,0.0,0.35]);
        }
        shade.visible=show;
        if show && !was {
            crate::hatch_native::show_passive(&shade.window);
            // Drawn once more now that it is up at its size: a frame
            // presented while hidden can be dropped.
            shade.window.request_redraw();
        } else if !show {shade.window.set_visible(false);}
    }

    pub(crate) fn hatch_badge_frame(&mut self) {
        if self.hatch_state.completion.as_ref().is_some_and(|(_,at)|crate::clock::since(at).as_secs()>=6) || !self.behavior.hatch_notify {self.hatch_state.completion=None;}
        let notice=self.hatch_state.completion.is_some();
        let summary=crate::hatch_work::summary(&self.hatch_state.work);
        let open=self.hatch_state.island_open.is_some();
        let mon=self.hatch_state.island_open.unwrap_or_else(||self.hatch_geometry().2);
        let (x,y,_,_,scale)=mon;
        let mut top=crate::hatch_native::top_area(x,y,scale);
        if let Some(n)=self.hatch_state.shot_notch {top.notch=Some(n);}
        let attached=open && top.notch.is_some();
        let show=attached || !self.hatch_state.badge_suppressed && (self.behavior.hatch_status && (summary!="Hatch · ready" || self.hatch_state.main_hidden) || notice)
            && self.hatch.as_ref().is_none_or(|h|!h.visible);
        // Lamps any way (hatch_lamps.rs): round the camera housing, a tab from the top edge on a Mac,
        // or one from the side the drawer comes in from, whichever look is chosen.
        match (top.notch,self.hatch_side()) {
            (Some(n),_)=>self.hatch_badge_island(show,mon,n,attached),
            (None,Some(side))=>self.hatch_badge_edge(show,mon,side),
            (None,None)=>self.hatch_badge_lamps(show,mon,top.menu),
        }
    }
}
