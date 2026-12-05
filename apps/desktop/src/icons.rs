//! Nucleo UI icons (outline, 18px), tinted by the element's colour.

use rune::Icon;

pub static FOLDER: Icon = Icon::svg(
    "nucleo/cube",
    r#"<svg viewBox="0 0 18 18"><g fill="none" stroke="currentColor" stroke-linecap="round" stroke-linejoin="round" stroke-width="1.5"><polyline points="14.983 5.53 9 9 3.017 5.53"/><line x1="9" y1="15.938" x2="9" y2="9"/><path d="M7.997,2.332L3.747,4.797c-.617,.358-.997,1.017-.997,1.73v4.946c0,.713,.38,1.372,.997,1.73l4.25,2.465c.621,.36,1.386,.36,2.007,0l4.25-2.465c.617-.358,.997-1.017,.997-1.73V6.527c0-.713-.38-1.372-.997-1.73l-4.25-2.465c-.621-.36-1.386-.36-2.007,0Z"/></g></svg>"#,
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
