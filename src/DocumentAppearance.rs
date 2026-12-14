//! A shared immutable document palette, derived from the existing source editor.
use crate::{markdown, syntax, theme};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct DocumentAppearance {
    pub Background: u32,
    pub Roles: [u32; 8],
    pub HighContrast: bool,
}

impl DocumentAppearance {
    pub fn Current() -> Self {
        let (mut Background, mut Roles) = theme::syntax_colors();
        let HighContrast = theme::high_contrast();
        if HighContrast { unsafe {
            use windows_sys::Win32::Graphics::Gdi::{GetSysColor, COLOR_WINDOW, COLOR_WINDOWTEXT};
            Background = GetSysColor(COLOR_WINDOW); Roles.fill(GetSysColor(COLOR_WINDOWTEXT));
        } }
        Self { Background, Roles, HighContrast }
    }

    pub fn Reading(self) -> markdown::Colors {
        let R = self.Roles;
        let Surface = if self.HighContrast { self.Background } else { theme::mix(self.Background, R[0], 0.045) };
        let Border = if self.HighContrast { R[0] } else { theme::mix(self.Background, R[0], 0.22) };
        markdown::Colors {
            text: R[0], muted: R[syntax::COMMENT as usize], link: R[syntax::ENTITY as usize],
            heading: R[syntax::KEY as usize], emphasis: R[syntax::VARIABLE as usize], code: R[syntax::STRING as usize],
            code_bg: Surface, pre_bg: Surface, border: Border, border_muted: Border, mark: Surface,
            alerts: [
                (R[syntax::CONSTANT as usize], R[syntax::CONSTANT as usize]),
                (R[syntax::KEY as usize], R[syntax::KEY as usize]),
                (R[syntax::ENTITY as usize], R[syntax::ENTITY as usize]),
                (R[syntax::VARIABLE as usize], R[syntax::VARIABLE as usize]),
                (R[syntax::KEYWORD as usize], R[syntax::KEYWORD as usize]),
            ],
            syntax: [R[4], R[5], R[2], R[3], R[6], R[7], R[1], R[1], R[5]],
        }
    }
}

#[cfg(test)]
mod Tests {
    use super::*;
    #[test]
    fn ReadingRolesAreTheSameSourcePalette() {
        let Appearance = DocumentAppearance::Current();
        let Reading = Appearance.Reading();
        assert_eq!(Reading.text, Appearance.Roles[0]);
        assert_eq!(Reading.heading, Appearance.Roles[syntax::KEY as usize]);
        assert_eq!(Reading.emphasis, Appearance.Roles[syntax::VARIABLE as usize]);
        assert_eq!(Reading.code, Appearance.Roles[syntax::STRING as usize]);
        assert_eq!(Reading.link, Appearance.Roles[syntax::ENTITY as usize]);
    }
    #[test]
    fn HighContrastDoesNotIntroduceAccentOrSurfaceColors() {
        let Appearance = DocumentAppearance { Background: 0, Roles: [0xFFFFFF; 8], HighContrast: true };
        let Reading = Appearance.Reading();
        assert_eq!(Reading.pre_bg, 0); assert_eq!(Reading.code_bg, 0);
        assert_eq!(Reading.border, 0xFFFFFF);
        assert!(Reading.syntax.iter().all(|&Role| Role == 0xFFFFFF));
    }
}
