//! snesemu as a loadable core library: exports both libretro (`retro_*`) and emuforge C
//! (`emuforge_*`) interfaces over the core that snesemu's app plays.

use std::path::Path;

use forge_c::forge_app::files;
use forge_c::{Assets, Identity};
use snesemu_core::cartridge::without_copier;

const ASSETS: Assets = Assets {
    system_id: "snes",
    system_name: "Super Nintendo Entertainment System",
    controller_svg: Some(include_str!("../../../assets/controller/snesemu-controller.svg")),
    controller_layout: Some(include_str!("../../../assets/controller/snesemu-layout.toml")),
    icon_png: Some(include_bytes!("../../../packaging/linux/snesemu.png")),
    license: "MPL-2.0",
    repository: "emuforge/snesemu",
    identify: Some(identify),
};

fn identify(path: &Path) -> Result<Identity, String> {
    let file = files::read_game(path, snesemu::EMULATOR.files)?;
    let body = without_copier(&file);
    let header_skip = file.len() - body.len();
    Ok(Identity { id: files::game_id(body), header_skip, ..Identity::default() })
}

forge_libretro::export!(snesemu::CORE);
forge_c::export!(snesemu::CORE, ASSETS);
