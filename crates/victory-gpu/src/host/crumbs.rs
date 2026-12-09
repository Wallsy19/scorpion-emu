//! The title's texture copies and resolves a host list recorded since its
//! last reset, the last [`KEPT`] of them, for the crash report when the
//! list does not close: D3D12 refused a command recorded into it
//! (0x80070057), and without the debug layer nothing says which (run 81;
//! run 84 ended so after 81 minutes, with no warning before it).

use windows::Win32::Graphics::Direct3D12::{D3D12_RESOURCE_DESC, D3D12_RESOURCE_DIMENSION_TEXTURE3D, ID3D12Resource};

/// How many a list keeps.
pub(crate) const KEPT: usize = 48;

/// A host texture's layout as D3D12 has it, or a buffer footprint's (no
/// levels).
#[derive(Clone, Copy, Default, Debug, PartialEq, Eq)]
pub(crate) struct Shape {
    pub(crate) width: u64,
    pub(crate) height: u32,
    pub(crate) depth_or_layers: u16,
    pub(crate) levels: u16,
    pub(crate) format: u32,
    pub(crate) samples: u32,
    pub(crate) deep: bool,
}

impl Shape {
    pub(crate) fn of(texture: &ID3D12Resource) -> Shape {
        // SAFETY: a live resource.
        Shape::from_desc(&unsafe { texture.GetDesc() })
    }

    pub(crate) fn from_desc(d: &D3D12_RESOURCE_DESC) -> Shape {
        Shape {
            width: d.Width,
            height: d.Height,
            depth_or_layers: d.DepthOrArraySize,
            levels: d.MipLevels,
            format: d.Format.0 as u32,
            samples: d.SampleDesc.Count,
            deep: d.Dimension == D3D12_RESOURCE_DIMENSION_TEXTURE3D,
        }
    }

    /// A buffer footprint of `extent` texels of `format`.
    pub(crate) fn footprint(extent: [u32; 3], format: u32) -> Shape {
        Shape {
            width: u64::from(extent[0]),
            height: extent[1],
            depth_or_layers: u16::try_from(extent[2]).unwrap_or(u16::MAX),
            levels: 0,
            format,
            samples: 1,
            deep: true,
        }
    }
}

impl std::fmt::Display for Shape {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        if self.levels == 0 {
            return write!(f, "a footprint {}x{}x{} f{}", self.width, self.height, self.depth_or_layers, self.format);
        }
        let third = if self.deep { "deep" } else { "layers" };
        write!(
            f,
            "{}x{} {third} {} f{} levels {} samples {}",
            self.width, self.height, self.depth_or_layers, self.format, self.levels, self.samples
        )
    }
}

/// One command: what, into which host subresource of which layout, from
/// which; where in the destination, how much, and the source's or the
/// resolve's format.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Crumb {
    pub(crate) what: &'static str,
    pub(crate) dst: Shape,
    pub(crate) dst_sub: u32,
    pub(crate) src: Shape,
    pub(crate) src_sub: u32,
    pub(crate) at: [u32; 3],
    pub(crate) extent: [u32; 3],
    pub(crate) format: u32,
}

impl std::fmt::Display for Crumb {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(
            f,
            "{} into subresource {} of {} at {:?}, from subresource {} of {}, extent {:?}, format {}",
            self.what, self.dst_sub, self.dst, self.at, self.src_sub, self.src, self.extent, self.format
        )
    }
}

/// A list's crumbs: the last [`KEPT`], and how many it recorded.
#[derive(Default)]
pub(crate) struct Crumbs {
    ring: Vec<Crumb>,
    recorded: u64,
}

impl Crumbs {
    pub(crate) fn push(&mut self, crumb: Crumb) {
        if self.ring.len() < KEPT {
            self.ring.push(crumb);
        } else {
            self.ring[(self.recorded % KEPT as u64) as usize] = crumb;
        }
        self.recorded += 1;
    }

    pub(crate) fn clear(&mut self) {
        self.ring.clear();
        self.recorded = 0;
    }

    /// The crumbs kept, oldest first, each with its number in the list.
    pub(crate) fn kept(&self) -> impl Iterator<Item = (u64, &Crumb)> {
        let first = self.recorded - self.ring.len() as u64;
        (first..self.recorded).map(move |n| (n + 1, &self.ring[(n % KEPT as u64) as usize]))
    }

    /// For the crash report: a line for each kept, oldest first.
    pub(crate) fn report(&self) -> String {
        use std::fmt::Write;
        if self.recorded == 0 {
            return "the list recorded no texture copy or resolve of the title's".into();
        }
        let mut text = format!(
            "the title's texture copies and resolves in the list: {} recorded, the last {}:",
            self.recorded,
            self.ring.len()
        );
        for (n, crumb) in self.kept() {
            let _ = write!(text, "\n  {n}: {crumb}");
        }
        text
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn crumb(n: u32) -> Crumb {
        Crumb {
            what: "copy",
            dst: Shape { width: 64, height: 64, depth_or_layers: 1, levels: 7, format: 98, samples: 1, deep: false },
            dst_sub: n,
            src: Shape::footprint([16, 16, 1], 98),
            src_sub: 0,
            at: [0; 3],
            extent: [16, 16, 1],
            format: 98,
        }
    }

    #[test]
    fn keeps_the_last_ones_in_order() {
        let mut crumbs = Crumbs::default();
        assert!(crumbs.report().contains("no texture copy"));
        for n in 0..(KEPT as u32 + 5) {
            crumbs.push(crumb(n));
        }
        let kept: Vec<_> = crumbs.kept().map(|(n, c)| (n, c.dst_sub)).collect();
        assert_eq!(kept.len(), KEPT);
        assert_eq!(kept[0], (6, 5), "the oldest kept is the sixth recorded");
        assert_eq!(*kept.last().unwrap(), (KEPT as u64 + 5, KEPT as u32 + 4));
        let report = crumbs.report();
        assert!(report.starts_with(&format!("the title's texture copies and resolves in the list: {} recorded, the last {KEPT}:", KEPT + 5)));
        assert!(report.contains("copy into subresource 5 of 64x64 layers 1 f98 levels 7 samples 1 at [0, 0, 0], from subresource 0 of a footprint 16x16x1 f98"));
        crumbs.clear();
        assert_eq!(crumbs.kept().count(), 0);
    }
}
