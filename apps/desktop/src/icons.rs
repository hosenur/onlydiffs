//! Nucleo UI icons (outline, 18px), tinted by the element's colour.

use rune::Icon;

/// The project, left of its name in the sidebar header: an outlined box with its right face
/// tinted.
pub static PROJECT: Icon = Icon::svg(
    "nucleo/box-3d",
    r##"<svg viewBox="0 0 24 24"><g fill="none"><path d="M12 23V11L22 6V18L12 23Z" fill="currentColor" fill-opacity="0.3"/><path d="M12 11V23" stroke="currentColor"/><path d="M22 6L12 11L2 6" stroke="currentColor"/><path d="M21.4472 5.72361L12.6708 1.33541C12.2485 1.12426 11.7515 1.12426 11.3292 1.33541L2.55279 5.72361C2.214 5.893 2 6.23926 2 6.61803V17.382C2 17.7607 2.214 18.107 2.55279 18.2764L11.3292 22.6646C11.7515 22.8757 12.2485 22.8757 12.6708 22.6646L21.4472 18.2764C21.786 18.107 22 17.7607 22 17.382V6.61803C22 6.23926 21.786 5.893 21.4472 5.72361Z" stroke="currentColor"/></g></svg>"##,
);

pub static BRANCH: Icon = Icon::svg(
    "nucleo/code-branch",
    r#"<svg viewBox="0 0 18 18"><g fill="none" stroke="currentColor" stroke-linecap="round" stroke-linejoin="round" stroke-width="1.5"><line x1="4.75" y1="5.75" x2="4.75" y2="12.25"/><path d="M13.25,5.75v1c0,1.105-.895,2-2,2H6.75c-1.105,0-2,.895-2,2"/><circle cx="4.75" cy="3.75" r="2"/><circle cx="13.25" cy="3.75" r="2"/><circle cx="4.75" cy="14.25" r="2"/></g></svg>"#,
);

pub static ZOOM: Icon = Icon::svg(
    "nucleo/arrows-expand-diagonal",
    r#"<svg viewBox="0 0 18 18"><g fill="none" stroke="currentColor" stroke-linecap="round" stroke-linejoin="round" stroke-width="1.5"><polyline points="10.75 2.75 15.25 2.75 15.25 7.25"/><line x1="15.25" y1="2.75" x2="10.75" y2="7.25"/><polyline points="2.75 10.75 2.75 15.25 7.25 15.25"/><line x1="2.75" y1="15.25" x2="7.25" y2="10.75"/></g></svg>"#,
);

pub static RESTORE: Icon = Icon::svg(
    "nucleo/arrows-reduce-diagonal",
    r#"<svg viewBox="0 0 18 18"><g fill="none" stroke="currentColor" stroke-linecap="round" stroke-linejoin="round" stroke-width="1.5"><polyline points="15.25 7.25 10.75 7.25 10.75 2.75"/><line x1="10.75" y1="7.25" x2="15.25" y2="2.75"/><polyline points="7.25 15.25 7.25 10.75 2.75 10.75"/><line x1="7.25" y1="10.75" x2="2.75" y2="15.25"/></g></svg>"#,
);
