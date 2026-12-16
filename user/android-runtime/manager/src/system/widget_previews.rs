//! Generated widget previews belong to one temporary app session. Android
//! can read back its own RemoteViews; this service never executes their actions.
use super::*;

// Only flat RemoteViews are retained. No handles or shared bitmap FDs
// cross the provider boundary. The reply fits in one Binder transaction.
pub(super) const LIMIT: i32 = 256 * 1024;
const BUDGET: usize = 2 * 1024 * 1024;
const CATEGORIES: i32 = 1 | 2 | 4; // home screen, keyguard, search box

struct Preview {
    component: usize,
    categories: i32,
    bytes: Vec<u8>,
}

#[derive(Default)]
pub(super) struct Previews(Vec<Preview>);
impl Previews {
    fn remove(&mut self, component: usize, categories: i32) {
        self.0.retain_mut(|old| {
            if old.component == component {
                old.categories &= !categories;
            }
            old.categories != 0
        });
    }

    pub(super) fn request(&mut self, Query { code, p, out, pkg }: Query<'_>) -> Result {
        let read = code == WIDGET_PREVIEW_GET;
        if read && !owner(p, pkg) || p.int() != Ok(1) || !owner(p, pkg) {
            return out.status(Security);
        }
        let name = p.name()?;
        if read && p.int() != Ok(0) {
            return out.status(Security);
        }
        let categories = p.int()?;
        if categories == 0 || categories & !CATEGORIES != 0 {
            return out.status(IllegalArgument);
        }
        let catalog = &pkg.data()?.catalog;
        let Some(component) = catalog
            .widgets
            .iter()
            .map(|entry| entry.component)
            .find(|i| {
                let c = &catalog.components[*i];
                c.name == name && c.state.get() != 2
            })
        else {
            return if read {
                answer(out, 0)
            } else {
                out.status(IllegalArgument)
            };
        };
        if code == WIDGET_PREVIEW_SET {
            if p.int() != Ok(1) || p.remaining() < 4 || p.remaining() % 4 != 0 {
                return out.status(IllegalArgument);
            }
            let size = p.remaining();
            let kept: usize = self
                .0
                .iter()
                .filter(|old| old.component != component || old.categories & !categories != 0)
                .map(|old| old.bytes.len())
                .sum();
            if size > LIMIT || kept + size as usize > BUDGET {
                return answer(out, 0);
            }
            let Ok(bytes) = p.flat(p.pos(), size) else {
                return answer(out, 0);
            };
            // Commit after the entire replacement is accepted. Do not
            // invalidate other categories served by the previous preview.
            self.remove(component, categories);
            self.0.push(Preview {
                component,
                categories,
                bytes,
            });
            println!("APK_WIDGET_PREVIEW_SET categories={categories} bytes={size}");
            return answer(out, 1);
        }
        p.finish()?;
        if read {
            let Some(found) = self
                .0
                .iter()
                .rev()
                .find(|old| old.component == component && old.categories & categories != 0)
            else {
                return answer(out, 0);
            };
            let preview = Frame::from_flat(&found.bytes)?;
            answer(out, 1)?;
            out.copy(&preview)
        } else {
            self.remove(component, categories);
            out.success()
        }
    }
}
