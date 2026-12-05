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

// Agent logos from svgl.app. Claude Code keeps its own colour; the others draw in the
// element's colour so they read on light and dark themes alike.

pub static CLAUDE: Icon = Icon::svg("svgl/claude-code", r##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24"> <path clip-rule="evenodd" d="M20.998 10.949H24v3.102h-3v3.028h-1.487V20H18v-2.921h-1.487V20H15v-2.921H9V20H7.488v-2.921H6V20H4.487v-2.921H3V14.05H0V10.95h3V5h17.998v5.949zM6 10.949h1.488V8.102H6v2.847zm10.51 0H18V8.102h-1.49v2.847z" fill="#D97757" fill-rule="evenodd" /> </svg>"##);

/// OpenAI's mark, for Codex.
pub static OPENAI: Icon = Icon::svg("svgl/openai", r##"<svg width="611" height="611" viewBox="0 0 611 611" fill="none" xmlns="http://www.w3.org/2000/svg"> <path fill-rule="evenodd" clip-rule="evenodd" d="M252.794 108.802C289.191 99.0484 326.265 110.305 351.148 135.135C385.113 126.072 422.85 134.862 449.492 161.505C476.136 188.149 484.925 225.888 475.862 259.85V259.854C500.696 284.735 511.95 321.81 502.198 358.207C492.447 394.602 464.161 421.084 430.215 430.217C421.083 464.162 394.603 492.448 358.206 502.199C321.812 511.951 284.734 500.693 259.852 475.864C225.887 484.927 188.15 476.137 161.507 449.495C134.864 422.851 126.073 385.111 135.136 351.149C110.304 326.266 99.0496 289.192 108.801 252.795C118.552 216.4 146.84 189.918 180.784 180.785C189.917 146.841 216.396 118.553 252.794 108.802ZM374.292 407.145C374.292 411.271 372.092 415.086 368.517 417.148L283.723 466.102C302.487 480.585 327.555 486.459 352.217 479.852C386.997 470.532 410.068 439.312 410.555 405.006V317.717C410.555 315.08 409.125 312.621 406.843 311.303L374.292 292.509V407.145ZM251.868 415.897C248.296 417.959 243.893 417.959 240.317 415.897L155.526 366.942C152.366 390.436 159.811 415.08 177.866 433.136H177.863C203.325 458.594 241.896 462.962 271.85 446.232L347.449 402.586C349.735 401.268 351.148 398.8 351.148 396.163V358.579L251.868 415.897ZM368.602 220.628C366.319 219.309 363.474 219.318 361.191 220.637L328.641 239.431L427.921 296.749C431.496 298.811 433.697 302.627 433.697 306.752V404.661C455.622 395.654 473.244 376.881 479.851 352.218C489.169 317.442 473.668 281.85 444.201 264.274L368.602 220.628ZM177.303 206.34C155.377 215.348 137.756 234.122 131.148 258.783C121.832 293.561 137.331 329.153 166.799 346.727L242.398 390.373C244.68 391.692 247.525 391.684 249.807 390.366L282.357 371.572L183.078 314.253C179.504 312.189 177.303 308.375 177.303 304.251V206.34ZM259.849 279.145V331.858L305.5 358.213L351.15 331.858V279.145L305.5 252.789L259.849 279.145ZM327.276 144.9C308.512 130.418 283.445 124.543 258.782 131.15C224.002 140.471 200.931 171.691 200.445 205.995V293.286C200.445 295.923 201.875 298.381 204.158 299.7L236.707 318.493V203.856C236.707 199.731 238.909 195.916 242.483 193.853L327.276 144.9ZM433.137 177.867C407.675 152.407 369.103 148.038 339.149 164.769L263.55 208.415C261.265 209.734 259.852 212.202 259.852 214.838V252.423L359.132 195.105C362.703 193.041 367.108 193.041 370.682 195.105L455.473 244.06C458.635 220.567 451.189 195.922 433.135 177.867H433.137Z" fill="currentColor"/> </svg>"##);

/// For OpenCode sessions, which the status doesn't show yet.
#[allow(dead_code)]
pub static OPENCODE: Icon = Icon::svg("svgl/opencode", r##"<svg viewBox="0 0 512 512"><path d="M320 224V352H192V224H320Z" fill="currentColor" fill-opacity="0.35"/><path fill-rule="evenodd" clip-rule="evenodd" d="M384 416H128V96H384V416ZM320 160H192V352H320V160Z" fill="currentColor"/></svg>"##);

/// Rex's app icon (svgl.app has no Rex), decoded once from the 64 px PNG it ships.
pub fn rex() -> rune::Pixels {
    thread_local! {
        static REX: rune::Pixels = decode_png(include_bytes!("../assets/agents/rex.png"));
    }
    REX.with(Clone::clone)
}

fn decode_png(bytes: &[u8]) -> rune::Pixels {
    let mut decoder = png::Decoder::new(std::io::Cursor::new(bytes));
    decoder.set_transformations(png::Transformations::normalize_to_color8() | png::Transformations::ALPHA);
    let mut reader = decoder.read_info().expect("the bundled Rex icon is a PNG");
    let mut rgba = vec![0; reader.output_buffer_size().expect("a sane size")];
    let info = reader.next_frame(&mut rgba).expect("the bundled Rex icon decodes");
    rgba.truncate(info.buffer_size());
    rune::Pixels::from_rgba(info.width, info.height, rgba)
}
