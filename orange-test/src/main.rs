//! `orange-test <disc> [--frames N] [--tty] [--expect TEXT] [--trace] [--bench] [--regs] [--shot PNG] [--ta-dump FILE] [--pcs|--pcs-full|--pcs-exc] [--watch LO-HI[@N]] [--peek ADDR]`: boot a disc headless and
//! check it. Exit 0 = pass, 1 = a check failed, 2 = an error.

use std::path::PathBuf;
use std::process::ExitCode;

fn main() -> ExitCode {
    let mut args = std::env::args().skip(1);
    let mut disc: Option<PathBuf> = None;
    let mut frames = 60u32;
    let mut tty = false;
    let mut expect: Vec<String> = Vec::new();
    let mut trace = false;
    let mut bench = false;
    let mut regs = false;
    let mut pcs = false;
    let mut pcs_full = false;
    let mut pcs_exc = false;
    let mut pcs_code = None;
    let mut pcs_enter: Option<(u32, u32, u64)> = None;
    let mut pcs_enter_after = 0u32;
    let mut pcs_enter_skip = 0u32;
    let mut watch: Option<(u32, u32)> = None;
    let mut watch_skip = 0u64;
    let mut watch_w = false;
    let mut peeks: Vec<u32> = Vec::new();
    let mut event_log: Option<(u64, u64)> = None;
    let mut aram_reads = false;
    let mut arm_watch: Option<(u32, u32)> = None;
    let mut arm_disasm: Option<(u32, u32)> = None;
    let mut tex_candidates: Vec<(u32, u32, u32, PathBuf)> = Vec::new();
    let mut tex_stats: Vec<(u32, u32, u32)> = Vec::new();
    let mut timeline: Option<u32> = None;
    let mut presses: Vec<(u16, u32, u32)> = Vec::new();
    let mut census_from = 0u32;
    let mut tex_rough: Vec<(u32, u32, u32, bool)> = Vec::new();
    let mut tex_words: Vec<(u32, u32, u32, bool)> = Vec::new();
    let mut tex_layout: Vec<(u32, u32, u32, Option<[u32; 4]>)> = Vec::new();
    let mut co_resident: Option<(u32, u32)> = None;
    let mut hot_from: Option<u32> = None;
    let mut vectors = false;
    let mut sys_reads = false;
    let mut tex_b26: Vec<(u32, u32, u32, PathBuf)> = Vec::new();
    let mut tex_clut = false;
    let mut shot: Option<PathBuf> = None;
    let mut shot_every: Option<u32> = None;
    let mut ta_dump: Option<PathBuf> = None;
    let mut regs_at: Option<u32> = None;
    let mut flash_writes: Vec<(usize, Vec<u8>)> = Vec::new();
    let mut reg_reads: Vec<(u32, u32)> = Vec::new();
    let mut gd_word2: Option<u32> = None;
    let mut sysinfo8: Option<u16> = None;
    let mut pvr_regs: Vec<(u32, u32)> = Vec::new();
    let mut tracks = false;
    let mut tex_list = false;
    let mut aica_regs: Option<PathBuf> = None;
    let mut wav: Option<PathBuf> = None;
    while let Some(a) = args.next() {
        match a.as_str() {
            "--frames" => match args.next().and_then(|v| v.parse().ok()) {
                Some(n) => frames = n,
                None => return usage("--frames needs a number"),
            },
            "--tty" => tty = true,
            "--expect" => match args.next() {
                Some(t) => expect.push(t),
                None => return usage("--expect needs text"),
            },
            "--trace" => trace = true,
            "--bench" => bench = true,
            "--regs" => regs = true,
            "--pcs" => pcs = true,
            "--pcs-exc" => {
                pcs = true;
                pcs_exc = true;
            }
            s if s.starts_with("--pcs-exc=") => match u32::from_str_radix(&s[10..], 16) {
                Ok(c) => {
                    pcs = true;
                    pcs_exc = true;
                    pcs_code = Some(c);
                }
                Err(_) => return usage("--pcs-exc=CODE needs a hex exception code"),
            },
            "--pcs-enter" => match args.next().and_then(|v| {
                let (v, after) = v.split_once('+').map_or((v.as_str(), "0"), |(v, n)| (v, n));
                let (v, nth) = v.split_once('#').map_or((v, "1"), |(v, k)| (v, k));
                let (range, from) = v.split_once('@').map_or((v, "0"), |(r, f)| (r, f));
                let (lo, hi) = parse_range(range)?;
                let nth = nth.parse::<u32>().ok().filter(|&k| k >= 1)?;
                Some(((lo, hi, from.parse::<u64>().ok()?), nth, after.parse::<u32>().ok()?))
            }) {
                Some((e, nth, after)) => {
                    pcs = true;
                    pcs_full = true;
                    pcs_enter = Some(e);
                    pcs_enter_skip = nth - 1;
                    pcs_enter_after = after.min(orange_core::PcRing::LEN as u32 - 1);
                }
                None => {
                    return usage(
                        "--pcs-enter needs LO-HI[@FIELD][#K][+N] (hex PCs; from that field on; the K-th entry; N instructions past it)",
                    );
                }
            },
            "--pcs-full" => {
                pcs = true;
                pcs_full = true;
            }
            "--peek" => match args.next().and_then(|v| u32::from_str_radix(&v, 16).ok()) {
                Some(a) => peeks.push(a),
                None => return usage("--peek needs a hex address"),
            },
            // FROM-TO (decimal fields) -> every Holly raise/ack and PVR register write in those
            // fields, in order (diagnostics)
            "--event-log" => match args.next().and_then(|v| {
                let (a, b) = v.split_once('-')?;
                Some((a.parse().ok()?, b.parse().ok()?))
            }) {
                Some(w) => event_log = Some(w),
                None => return usage("--event-log needs FROM-TO (fields)"),
            },
            "--aram-reads" => aram_reads = true,
            // orange-sw's texture sampling, off by default until the encoding is settled
            "--texturing" => orange_sw::set_texturing(true),
            "--arm-watch" => match args.next().and_then(|v| parse_range(&v)) {
                // sound RAM as the SH-4 sees it (00800000h-009FFFFFh), or as offsets
                Some((lo, hi)) => arm_watch = Some((lo & 0x1F_FFFF, hi & 0x1F_FFFF)),
                None => return usage("--arm-watch needs LO-HI (hex, sound RAM)"),
            },
            // the AICA's register protocol is determined by testing and by inspection of how games'
            // sound drivers use the chip; nothing is copied, and a listing stays on the machine that made it
            // ADDR:WxH:OUT.png -> one sheet of the fixed candidate decodings (commercial images:
            // never committed; 2026-10-20)
            "--tex-candidates" => match args.next().and_then(|v| {
                let mut p = v.splitn(3, ':');
                let addr = u32::from_str_radix(p.next()?, 16).ok()?;
                let (w, h) = p.next()?.split_once('x')?;
                Some((addr, w.parse().ok()?, h.parse().ok()?, PathBuf::from(p.next()?)))
            }) {
                Some(t) => tex_candidates.push(t),
                None => return usage("--tex-candidates needs ADDR:WxH:OUT.png (hex address in texture memory)"),
            },
            // ADDR:WxH -> counts of the top nibble of a bit-30 (VQ) texture's texels (1555 vs.
            // 4444, decided 2026-10-20; predictions recorded before the first run)
            "--tex-stats" => match args.next().and_then(|v| {
                let (addr, wh) = v.split_once(':')?;
                let (w, h) = wh.split_once('x')?;
                Some((u32::from_str_radix(addr, 16).ok()?, w.parse().ok()?, h.parse().ok()?))
            }) {
                Some(t) => tex_stats.push(t),
                None => return usage("--tex-stats needs ADDR:WxH (hex address in texture memory)"),
            },
            // NAME@FROM-TO -> hold a port-A button over those fields (start, a, b, up, down)
            "--press" => match args.next().and_then(|v| {
                let (name, span) = v.split_once('@')?;
                let (from, to) = span.split_once('-')?;
                use orange_core::maple::*;
                let b = match name {
                    "start" => BUTTON_START,
                    "a" => BUTTON_A,
                    "b" => BUTTON_B,
                    "up" => BUTTON_UP,
                    "down" => BUTTON_DOWN,
                    _ => return None,
                };
                Some((b, from.parse().ok()?, to.parse().ok()?))
            }) {
                Some(p) => presses.push(p),
                None => return usage("--press needs NAME@FROM-TO (start, a, b, up, down; fields)"),
            },
            // N -> one line of counters every N fields (diagnostics)
            // N -> the texture census counts renders from field N on (diagnostics)
            // ADDR:WxH[:vq] -> the smoothness of each 16-bit decode (pre-registered
            // 2026-10-20; counts only)
            "--tex-roughness" => match args.next().and_then(|v| {
                let mut p = v.split(':');
                let addr = u32::from_str_radix(p.next()?, 16).ok()?;
                let (w, h) = p.next()?.split_once('x')?;
                let vq = match p.next() {
                    None => false,
                    Some("vq") => true,
                    Some(_) => return None,
                };
                Some((addr, w.parse().ok()?, h.parse().ok()?, vq))
            }) {
                Some(t) => tex_rough.push(t),
                None => return usage("--tex-roughness needs ADDR:WxH[:vq] (hex address in texture memory)"),
            },
            // ADDR:WxH[:vq] -> the distinct raw 16-bit texel words (the standing binary-like
            // filter, CLEAN-ROOM 2026-10-21; format-free, counts only)
            "--tex-words" => match args.next().and_then(|v| {
                let mut p = v.split(':');
                let addr = u32::from_str_radix(p.next()?, 16).ok()?;
                let (w, h) = p.next()?.split_once('x')?;
                let vq = match p.next() {
                    None => false,
                    Some("vq") => true,
                    Some(_) => return None,
                };
                Some((addr, w.parse().ok()?, h.parse().ok()?, vq))
            }) {
                Some(t) => tex_words.push(t),
                None => return usage("--tex-words needs ADDR:WxH[:vq] (hex address in texture memory)"),
            },
            // ADDR:WxH[:X0-X1,Y0-Y1] -> the bit-26 layout test, T0 against L1 over the whole
            // texture or a texel region (CLEAN-ROOM, pre-registered 2026-10-21; counts only)
            "--tex-layout" => match args.next().and_then(|v| {
                let mut p = v.split(':');
                let addr = u32::from_str_radix(p.next()?, 16).ok()?;
                let (w, h) = p.next()?.split_once('x')?;
                let region = match p.next() {
                    None => None,
                    Some(r) => {
                        let (xs, ys) = r.split_once(',')?;
                        let (x0, x1) = xs.split_once('-')?;
                        let (y0, y1) = ys.split_once('-')?;
                        Some([x0.parse().ok()?, x1.parse().ok()?, y0.parse().ok()?, y1.parse().ok()?])
                    }
                };
                Some((addr, w.parse().ok()?, h.parse().ok()?, region))
            }) {
                Some(t) => tex_layout.push(t),
                None => return usage("--tex-layout needs ADDR:WxH[:X0-X1,Y0-Y1] (hex address, texel region)"),
            },
            // the VBR at each logged exception, and the words at VBR + 100h, + 400h, + 600h at the
            // end (the stall census, group A; runtime values only)
            "--vectors" => vectors = true,
            "--wav" => match args.next() {
                Some(p) => wav = Some(PathBuf::from(p)),
                None => return usage("--wav needs OUT.wav"),
            },
            "--aica-regs" => match args.next() {
                Some(p) => aica_regs = Some(PathBuf::from(p)),
                None => return usage("--aica-regs needs OUT.tsv"),
            },
            // the system area's data reads against what our boot left there (group A)
            "--sys-reads" => sys_reads = true,
            // N -> every data read by address from field N on, with counts and the last value
            // (the stall census, 2026-10-21; instruction fetches excluded; runtime values only)
            "--hot-reads" => match args.next().and_then(|v| v.parse::<u32>().ok()) {
                Some(n) => hot_from = Some(n),
                None => return usage("--hot-reads needs a field number"),
            },
            // A,B -> renders whose polygons draw both texture addresses (the bit-26 test's
            // co-residency step; counts only)
            "--co-resident" => match args.next().and_then(|v| {
                let (a, b) = v.split_once(',')?;
                Some((u32::from_str_radix(a, 16).ok()?, u32::from_str_radix(b, 16).ok()?))
            }) {
                Some(t) => co_resident = Some(t),
                None => return usage("--co-resident needs A,B (hex texture addresses)"),
            },
            // ADDR:WxH:OUT.png -> the bit-26 candidate layouts B1-B5, fixed before looking
            // (2026-10-20; commercial images: never committed)
            "--tex-b26" => match args.next().and_then(|v| {
                let mut p = v.splitn(3, ':');
                let addr = u32::from_str_radix(p.next()?, 16).ok()?;
                let (w, h) = p.next()?.split_once('x')?;
                Some((addr, w.parse().ok()?, h.parse().ok()?, PathBuf::from(p.next()?)))
            }) {
                Some(t) => tex_b26.push(t),
                None => return usage("--tex-b26 needs ADDR:WxH:OUT.png (hex address in texture memory)"),
            },
            // the locked 8-candidate CLUT test over every code-5/6 texture drawn (fixed
            // 2026-10-20)
            "--tex-clut" => tex_clut = true,
            "--census-from" => match args.next().and_then(|v| v.parse::<u32>().ok()) {
                Some(n) => census_from = n,
                None => return usage("--census-from needs a field number"),
            },
            "--timeline" => match args.next().and_then(|v| v.parse::<u32>().ok()).filter(|&n| n > 0) {
                Some(n) => timeline = Some(n),
                None => return usage("--timeline needs a number of fields"),
            },
            "--arm-disasm" => match args.next().and_then(|v| parse_range(&v)) {
                Some((lo, hi)) => arm_disasm = Some((lo & 0x1F_FFFC, hi & 0x1F_FFFF)),
                None => return usage("--arm-disasm needs LO-HI (hex, sound RAM)"),
            },
            "--watch" => match args.next().and_then(|v| {
                let (v, w) = v.strip_suffix(":w").map_or((v.as_str(), false), |v| (v, true));
                watch_w = w;
                let (range, n) = v.split_once('@').map_or((v, "0"), |(r, n)| (r, n));
                Some((parse_range(range)?, n.parse::<u64>().ok()?))
            }) {
                Some((r, n)) => {
                    watch = Some(r);
                    watch_skip = n;
                    pcs = true;
                }
                None => return usage("--watch needs LO-HI[@N] (hex physical addresses; skip N accesses)"),
            },
            "--regs-at" => match args.next().and_then(|v| u32::from_str_radix(&v, 16).ok()) {
                Some(a) => regs_at = Some(a),
                None => return usage("--regs-at needs a hex PC"),
            },
            // ADDR=VAL (hex physical address, hex value) -> an unmodelled register reads VAL
            // (value variation, run-only; diagnostics)
            "--reg-read" => match args.next().and_then(|v| {
                let (a, val) = v.split_once('=')?;
                Some((u32::from_str_radix(a, 16).ok()?, u32::from_str_radix(val, 16).ok()?))
            }) {
                Some(r) => reg_reads.push(r),
                None => return usage("--reg-read needs ADDR=VAL (hex)"),
            },
            // the disc's track table: a .chd's raw metadata, then our track model (diagnostics)
            "--tracks" => tracks = true,
            // every texture the census saw (no cap), with its code, VQ/mip bits and how many of its
            // bytes lie in a render target; then the targets (diagnostics, counts only)
            "--tex-list" => tex_list = true,
            // N (decimal): CHECK_COMMAND's word 2 = sectors x N (value variation, run-only)
            "--gd-word2" => match args.next().and_then(|v| v.parse::<u32>().ok()) {
                Some(n) => gd_word2 = Some(n),
                None => return usage("--gd-word2 needs a number (bytes per sector)"),
            },
            // ADDR=VAL (hex): a read-only PVR register (ID 005F8000, REVISION 005F8004) reads VAL
            // (value variation, run-only)
            "--pvr-reg" => match args.next().and_then(|v| {
                let (a, val) = v.split_once('=')?;
                let a = u32::from_str_radix(a, 16).ok()?;
                (a == 0x005F_8000 || a == 0x005F_8004).then_some((a, u32::from_str_radix(val, 16).ok()?))
            }) {
                Some(r) => pvr_regs.push(r),
                None => return usage("--pvr-reg needs 5F8000=VAL or 5F8004=VAL (hex)"),
            },
            // VAL (hex, 16 bits): the factory block's word at offset 8 (8C000070h, and the flash's
            // copy at 1A05Eh) reads VAL (value variation, run-only)
            "--sysinfo8" => match args.next().and_then(|v| u16::from_str_radix(&v, 16).ok()) {
                Some(v) => sysinfo8 = Some(v),
                None => return usage("--sysinfo8 needs a 16-bit hex value"),
            },
            "--flash-write" => match args.next().and_then(|v| {
                let (off, hex) = v.split_once('=')?;
                let off = u32::from_str_radix(off, 16).ok()? as usize;
                let bytes = (0..hex.len() / 2).map(|i| u8::from_str_radix(&hex[2 * i..2 * i + 2], 16).ok()).collect::<Option<Vec<u8>>>()?;
                (hex.len() % 2 == 0).then_some((off, bytes))
            }) {
                Some(w) => flash_writes.push(w),
                None => return usage("--flash-write needs OFFSET=HEXBYTES (hex)"),
            },
            "--ta-dump" => match args.next() {
                Some(p) => ta_dump = Some(PathBuf::from(p)),
                None => return usage("--ta-dump needs a path"),
            },
            "--shot-every" => match args.next().and_then(|v| v.parse::<u32>().ok()).filter(|&n| n > 0) {
                Some(n) => shot_every = Some(n),
                None => return usage("--shot-every needs a number of fields"),
            },
            "--shot" => match args.next() {
                Some(p) => shot = Some(PathBuf::from(p)),
                None => return usage("--shot needs a path"),
            },
            s if s.starts_with("--") => return usage(&format!("unknown flag {s}")),
            s => disc = Some(PathBuf::from(s)),
        }
    }
    let Some(disc) = disc else { return usage("no disc image") };
    let mut dc = match orange_core::Dreamcast::open(&disc) {
        Ok(dc) => dc,
        Err(e) => {
            eprintln!("orange-test: {}: {e}", disc.display());
            return ExitCode::from(2);
        }
    };
    if trace && let Some(m) = &dc.hle.meta {
        eprintln!(
            "IP.BIN: {:?} boot file {:?} areas {:?} product {:?} device {:?} version {:?} maker {:?}",
            m.title, m.boot_file, m.areas, m.product, m.device_info, m.version, m.maker_id
        );
    }
    if ta_dump.is_some() {
        dc.bus.ta_dump = Some(Vec::new());
    }
    // a run-only patch of the synthesized flash (observation runs; never written to disk)
    dc.bus.reg_reads.extend(reg_reads.iter().copied());
    dc.hle.word2_per_sector = gd_word2;
    if let Some(v) = sysinfo8 {
        dc.bus.write16(orange_core::boot::SYSINFO_AREA + 8, v);
        let at = (orange_core::boot::FACTORY_SYSINFO_AT + 8) as usize;
        dc.bus.flash[at..at + 2].copy_from_slice(&v.to_le_bytes());
    }
    for &(a, v) in &pvr_regs {
        dc.bus.pvr.regs[((a - 0x005F_8000) / 4) as usize] = v;
    }
    if tracks {
        if disc.extension().is_some_and(|e| e.eq_ignore_ascii_case("chd")) {
            match orange_core::disc::chd::metadata(&disc) {
                Ok(m) => m.iter().for_each(|t| eprintln!("chd meta {t}")),
                Err(e) => eprintln!("chd meta: {e}"),
            }
        }
        if let Some(d) = &dc.disc {
            for t in &d.tracks {
                eprintln!("track {} lba {} frames {} {}", t.number, t.lba, t.frames, if t.audio { "audio" } else { "data" });
            }
        }
    }
    for (off, bytes) in &flash_writes {
        match dc.bus.flash.get_mut(*off..off + bytes.len()) {
            Some(f) => f.copy_from_slice(bytes),
            None => return usage("--flash-write lies outside the flash"),
        }
    }
    if regs_at.is_some() && !dc.own_program() {
        // registers are never stepped on a title (2026-10-28; CLEAN-ROOM)
        return usage("--regs-at is for our own programs only (tests/roms), not titles");
    }
    dc.regs_at = regs_at.map(|pc| (pc, Vec::new()));
    // the texture-code census (counts only): textured polygons per word-3 code (bits 29-27), with
    // bit 30 and bit 26 counted beside them, over every render
    let census = std::rc::Rc::new(std::cell::RefCell::new(TexCensus { pair: co_resident, ..Default::default() }));
    let c = census.clone();
    dc.render_hook = Some(Box::new(move |job, vram| {
        c.borrow_mut().add(job);
        orange_sw::render_job(job, vram)
    }));
    if pcs {
        dc.pc_ring = Some(orange_core::PcRing {
            freeze_on_exception: pcs_exc,
            exception_code: pcs_code,
            freeze_enter: pcs_enter,
            enter_after: pcs_enter_after,
            enter_skip: pcs_enter_skip,
            ..Default::default()
        });
    }
    if watch.is_some() {
        dc.bus.watch = watch;
        dc.bus.watch_skip = watch_skip;
        dc.bus.watch_writes_only = watch_w;
        dc.bus.access_log.get_or_insert_with(Default::default);
    }
    if let Some(w) = event_log {
        dc.bus.holly.log = Some(Vec::new());
        dc.bus.holly.log_window = w;
    }
    if regs {
        dc.bus.access_log = Some(Default::default());
    }
    for &a in &peeks {
        eprintln!("peek {a:08X} at boot: {:08X}", dc.bus.peek32(a));
    }
    if aram_reads {
        dc.bus.aram_reads = Some(Default::default());
    }
    if aica_regs.is_some() {
        dc.bus.aica.reg_log = Some(Default::default());
    }
    if let Some((lo, hi)) = arm_watch {
        dc.bus.aica.arm_watch = Some(orange_core::aica::ArmWatch { lo, hi, ..Default::default() });
    }
    if sys_reads {
        dc.bus.start_sys_reads();
    }
    let t0 = std::time::Instant::now();
    let c0 = dc.cpu.cycles;
    let mut sound: Vec<i16> = Vec::new();
    for n in 1..=frames {
        dc.bus.maple.pressed = presses.iter().filter(|(_, from, to)| (*from..=*to).contains(&n)).fold(0, |m, (b, _, _)| m | b);
        if hot_from == Some(n) {
            dc.bus.hot_reads = Some(Default::default());
        }
        if n == census_from {
            *census.borrow_mut() = TexCensus { pair: co_resident, ..Default::default() };
        }
        dc.run_field();
        if wav.is_some() {
            sound.append(&mut dc.bus.aica.out);
        }
        if let Some(every) = timeline
            && n % every == 0
        {
            let ta = &dc.bus.pvr.ta;
            eprintln!(
                "timeline field {n} pc {:08X} renders {} ta packets {} skipped {} gd calls {} syscalls {}",
                dc.cpu.pc,
                census.borrow().jobs,
                ta.kinds.iter().sum::<u64>(),
                ta.skipped,
                dc.hle.gd_calls.values().sum::<u64>(),
                dc.hle.calls
            );
        }
        // --shot-every N: also PATH-<field>.png every N fields (diagnostics; never committed)
        if let (Some(every), Some(path)) = (shot_every, &shot)
            && n % every == 0
        {
            let p = path.with_file_name(format!("{}-{n:05}.png", path.file_stem().and_then(|s| s.to_str()).unwrap_or("shot")));
            if let Err(e) = save_png(&p, &dc.bus.pvr.scan_out(&dc.bus.vram)) {
                eprintln!("orange-test: {}: {e}", p.display());
                return ExitCode::from(2);
            }
        }
    }
    if bench {
        let secs = t0.elapsed().as_secs_f64();
        let instr = (dc.cpu.cycles - c0) as f64;
        println!(
            "{frames} fields in {secs:.3} s: {:.1} fields/s ({:.2}x real time), {:.1} MIPS",
            frames as f64 / secs,
            frames as f64 / secs / 59.94,
            instr / secs / 1e6
        );
    }
    let text = dc.tty();
    if tty {
        print!("{text}");
    }
    if trace {
        eprintln!(
            "fields {} cycles {} pc {:08X} unimplemented {} (last {}) syscalls {} unmodelled {}",
            dc.field,
            dc.cpu.cycles,
            dc.cpu.pc,
            dc.cpu.unimplemented,
            last_unimplemented(dc.cpu.last_unimplemented),
            dc.hle.calls,
            dc.bus.unmodelled
        );
        if !dc.hle.gd_calls.is_empty() {
            let calls: Vec<String> = dc.hle.gd_calls.iter().map(|((s, f), n)| format!("({s},{f}) x{n}")).collect();
            eprintln!("hle: GD vector calls (r6,r7): {}", calls.join(" "));
        }
        for l in &dc.hle.log {
            eprintln!("hle: {l}");
        }
        for l in &dc.bus.maple.log {
            eprintln!("{l}");
        }
        let a = &dc.bus.aica;
        eprintln!(
            "aica: running {} arm pc {:08X} instructions {} cycles {} fiqs {} cpu writes into sound RAM {}",
            a.running,
            a.arm.pc(),
            a.arm.instr_count,
            a.cycles,
            a.intc.fiqs_taken,
            a.cpu_writes
        );
        for l in &a.log {
            eprintln!("aica: {l}");
        }
        // the channel registers as one line (a driver touches hundreds), everything else in full
        let (chan, rest): (Vec<_>, Vec<_>) = a.other.iter().partition(|(addr, _)| (0x0080_0000..0x0080_2000).contains(*addr));
        if !chan.is_empty() {
            let w: u64 = chan.iter().map(|(_, e)| e.writes).sum();
            let r: u64 = chan.iter().map(|(_, e)| e.reads).sum();
            eprintln!("aica arm 00800000-00801FFF: {} addresses, r {r} w {w}", chan.len());
        }
        for (addr, e) in rest {
            eprintln!("aica arm {addr:08X} r {} w {} last {:08X} first pc {:08X}", e.reads, e.writes, e.last, e.first_pc);
        }
        let census = census.borrow();
        eprintln!("{census}");
        eprintln!("{}", census.ta);
        eprintln!("ta census: T1 {:?}", dc.bus.pvr.ta.framing);
        for (&(code, bank, addr), n) in &census.banks {
            eprintln!("tex bank code {code} bits26-21 {bank:02X} addr {addr:06X} polys {n}");
        }
        let mut types: Vec<(&u32, &u64)> = census.types.iter().collect();
        types.sort_by(|a, b| b.1.cmp(a.1).then(a.0.cmp(b.0)));
        for (w0, n) in types.iter().take(16) {
            eprintln!("tex census type {w0:08X} polys {n}");
        }
        let (sha, fw, fh) = orange_test::frame_sha1(&dc);
        eprintln!("frame sha1 {sha} {fw}x{fh}");
        for (a, v) in &dc.bus.g2dma.log {
            eprintln!("g2dma write {a:08X} = {v:08X}");
        }
        let h = &dc.bus.holly;
        for b in 0..32 {
            if h.raised[b] + h.acked[b] > 0 {
                eprintln!("holly 6900 bit {b} raised {} acked {}", h.raised[b], h.acked[b]);
            }
        }
        let ta = &dc.bus.pvr.ta;
        eprintln!("ta skipped {}", ta.skipped);
        eprintln!("ta bit-0 globals {} (forms 00/01, unreviewed: {})", ta.bit0_globals, ta.bit0_unreviewed);
        eprintln!("ta bit-6 triangles outside list 1 (unreviewed): {}", ta.bit6_other_lists);
        eprintln!("ta packet kinds {:?}", ta.kinds);
        let mut by: Vec<(&u32, &u64)> = ta.skipped_by.iter().collect();
        by.sort_by(|a, b| b.1.cmp(a.1).then(a.0.cmp(b.0)));
        for (w0, n) in by.iter().take(12) {
            eprintln!("ta skipped type {w0:08X} vertices {n}");
        }
        // each texture, with how many bytes of its 16-bit span in video RAM are non-zero (whether
        // anything was uploaded there)
        for (&(addr, w, h, bits), n) in census.seen.iter().take(32) {
            // texture addresses are in the 64-bit area: each byte through the same mapping the
            // decoders use
            let vram = &dc.bus.vram;
            let span = (w * h * 2) as usize;
            let nz = (addr as usize..addr as usize + span)
                .filter(|&at| vram[orange_core::pvr::vram64_to_32(at & (vram.len() - 1))] != 0)
                .count();
            eprintln!("tex {addr:06X} {w}x{h} bits31-26 {bits:02X} polys {n} nonzero {nz}/{span}");
            let verts: Vec<String> =
                census.first[&(addr, w, h, bits)].iter().map(|[x, y, u, v]| format!("({x:.1},{y:.1} uv {u:.4},{v:.4})")).collect();
            eprintln!("tex {addr:06X} first strip x,y uv: {}", verts.join(" "));
        }
        if tex_list {
            let vram = &dc.bus.vram;
            for &(sof, stride, h) in &census.targets {
                eprintln!("tex-list target sof {sof:06X} stride {stride} height {h} bytes {:06X}-{:06X}", sof, sof + stride * h);
            }
            for (&(addr, w, h, bits), n) in &census.seen {
                let (vq, mip) = (bits >> 4 & 1, bits >> 5 & 1);
                // the bytes the texture occupies: VQ = 2048 of codebook + one index per 2x2 block
                let span = if vq == 1 { 2048 + w * h / 4 } else { w * h * 2 };
                let inside = (addr..addr + span)
                    .filter(|&at| {
                        let p = orange_core::pvr::vram64_to_32(at as usize & (vram.len() - 1)) as u32;
                        census.targets.iter().any(|&(sof, stride, th)| (sof..sof + stride * th).contains(&p))
                    })
                    .count();
                eprintln!(
                    "tex-list {addr:06X} {w}x{h} code {} vq {vq} mip {mip} bits31-26 {bits:02X} polys {n} span {span} in-target {inside}",
                    bits >> 1 & 7
                );
                // the bit-26 census line: word values, the u, v range drawn, the gap to the next
                // distinct texture address (counts and runtime values only)
                let d = &census.detail[&(addr, w, h, bits)];
                let gap = census.seen.keys().map(|k| k.0).find(|&a| a > addr).map_or("none".to_string(), |a| format!("{}", a - addr));
                let w2: Vec<String> = d.word2.iter().map(|v| format!("{v:08X}")).collect();
                let uv = d.uv.map_or("none".to_string(), |[a, b, c, e]| format!("u {a:.4}..{b:.4} v {c:.4}..{e:.4}"));
                eprintln!(
                    "tex-detail {addr:06X} {w}x{h} b26 {} code {} vq {vq} mip {mip} bits25-21 {:?} word2 {} {uv} gap {gap}",
                    bits & 1,
                    bits >> 1 & 7,
                    d.bits25_21,
                    w2.join(",")
                );
            }
        }
        eprintln!("mailbox: {:?}", dc.mailbox());
        let ex: Vec<String> = dc.cpu.exc_log.iter().map(|(c, spc, _)| format!("{c:03X}@{spc:08X}")).collect();
        eprintln!("exceptions (first {}): {}", ex.len(), ex.join(" "));
        let o = &dc.bus.onchip;
        eprintln!(
            "sr {:08X} vbr {:08X} sleeping {} ipr {:04X?} tstr {} tcr {:?} pending {:?}",
            dc.cpu.sr,
            dc.cpu.vbr,
            dc.cpu.sleeping,
            o.intc.ipr,
            o.tmu.tstr,
            o.tmu.ch.iter().map(|c| c.tcr).collect::<Vec<_>>(),
            o.pending
        );
    }
    if let Some(log) = &dc.bus.access_log {
        // Unmodelled registers the program touched: address, reads, writes, first and last value.
        for (a, e) in log {
            let v = |x: Option<u32>| x.map_or("-".to_string(), |v| format!("{v:08X}"));
            eprintln!("reg {a:08X} r {} w {} first {} last {}", e.reads, e.writes, v(e.first_write), v(e.last_write));
        }
    }
    if let Some(log) = &dc.bus.holly.log {
        for (f, e) in log {
            eprintln!("event f{f} {e}");
        }
    }
    for &a in &peeks {
        eprintln!("peek {a:08X} at the end: {:08X}", dc.bus.peek32(a));
    }
    if let Some(m) = &dc.bus.aram_reads {
        let mut top: Vec<(&u32, &u64)> = m.iter().collect();
        top.sort_by(|a, b| b.1.cmp(a.1).then(a.0.cmp(b.0)));
        for (a, n) in top.iter().take(12) {
            eprintln!("aram read {a:08X} x{n}");
        }
    }
    for &(addr, w, h, vq) in &tex_rough {
        let r = tex_roughness(&dc.bus.vram, addr, w, h, vq);
        eprintln!("tex-roughness {addr:06X} {w}x{h}{} {r}", if vq { " vq" } else { "" });
    }
    for &(addr, w, h, region) in &tex_layout {
        let n = distinct_words(&dc.bus.vram, addr, w, h, false);
        let r = layout_verdict(&dc.bus.vram, addr, w, h, region);
        let at = region.map_or(String::new(), |[x0, x1, y0, y1]| format!(" region {x0}-{x1},{y0}-{y1}"));
        eprintln!("tex-layout {addr:06X} {w}x{h}{at}: distinct {n}{} | {r}", if n <= 2 { " (binary-like: void)" } else { "" });
    }
    if vectors {
        let mut seen = std::collections::BTreeSet::new();
        for &(c, spc, vbr) in &dc.cpu.exc_log {
            if seen.insert(c) {
                eprintln!("vectors: first {c:03X}@{spc:08X} with vbr {vbr:08X}");
            }
        }
        let mut vbrs: Vec<u32> = dc.cpu.exc_log.iter().map(|e| e.2).collect();
        vbrs.push(dc.cpu.vbr);
        vbrs.sort();
        vbrs.dedup();
        // these reads are the tool's, not the title's: keep them out of the read counts
        let (hot, sys) = (dc.bus.hot_reads.take(), dc.bus.sys_reads.take());
        for vbr in vbrs {
            for off in [0x100u32, 0x400, 0x600] {
                let words: Vec<u32> = (0..16).map(|i| dc.bus.peek32(vbr + off + 4 * i)).collect();
                let zero = words.iter().all(|&w| w == 0);
                let hex: Vec<String> = words.iter().map(|w| format!("{w:08X}")).collect();
                eprintln!("vectors: vbr {vbr:08X} +{off:03X}{}: {}", if zero { " ALL ZERO" } else { "" }, hex.join(" "));
            }
        }
        (dc.bus.hot_reads, dc.bus.sys_reads) = (hot, sys);
    }
    if let Some(t) = &dc.bus.sys_reads {
        let gap: Vec<_> = t.words.iter().filter(|(_, w)| w.read_before_write && w.boot == 0).collect();
        eprintln!("sys reads: {} words read; {} read before any write where our boot left 0", t.words.len(), gap.len());
        for (&(o, n), w) in &t.words {
            eprintln!(
                "sys read {:08X} w{n} x{} first {:08X} last {:08X} boot {:08X}{}{}",
                0x8C00_0000 + o,
                w.reads,
                w.first,
                w.last,
                w.boot,
                if w.read_before_write { " read-before-write" } else { "" },
                if w.read_before_write && w.boot == 0 { " GAP" } else { "" }
            );
        }
    }
    if let Some(h) = &dc.bus.hot_reads {
        // the 24 most-read addresses, by count
        let mut v: Vec<(&u32, &(u64, u32))> = h.iter().collect();
        v.sort_by(|a, b| b.1.0.cmp(&a.1.0).then(a.0.cmp(b.0)));
        eprintln!("hot reads from field {}: {} addresses", hot_from.unwrap_or(0), v.len());
        for (a, (n, last)) in v.iter().take(24) {
            eprintln!("hot read {a:08X} x{n} last {last:08X}");
        }
    }
    let m = dc.bus.holly.mask;
    eprintln!(
        "holly masks level 2 {:08X} {:08X} {:08X} level 4 {:08X} {:08X} {:08X} level 6 {:08X} {:08X} {:08X}",
        m[0][0], m[0][1], m[0][2], m[1][0], m[1][1], m[1][2], m[2][0], m[2][1], m[2][2]
    );
    if let Some((a, b)) = co_resident {
        let c = census.borrow().pair_counts;
        eprintln!("co-resident {a:06X} {b:06X}: renders drawing the first {} the second {} both {}", c[0], c[1], c[2]);
    }
    for &(addr, w, h, vq) in &tex_words {
        let n = distinct_words(&dc.bus.vram, addr, w, h, vq);
        eprintln!(
            "tex-words {addr:06X} {w}x{h}{}: distinct {n}{}",
            if vq { " vq" } else { "" },
            if n <= 2 { " (binary-like)" } else { "" }
        );
    }
    if tex_clut {
        // every code-5/6 texture, once per word-3 bits 31-21 it was drawn with, with the palette
        // of the last render that used it (VRAM as it stands at the end). Excluded, with counts:
        // VQ (bit 30) and mipmapped (bit 31), whose index layout is another question.
        let census = census.borrow();
        let (mut vq, mut mip) = (0, 0);
        for (&(addr, w, h, hi), (fmt, pal)) in &census.clut {
            if hi >> 9 & 1 != 0 {
                vq += 1;
            } else if hi >> 10 != 0 {
                mip += 1;
            } else {
                let r = clut_roughness(&dc.bus.vram, addr, w, h, hi << 21, *fmt, pal);
                eprintln!("tex-clut code {} {addr:06X} {w}x{h} bits31-21 {hi:03X} palette format {fmt} {r}", hi >> 6 & 7);
            }
        }
        eprintln!("tex-clut excluded: vq {vq} mipmapped {mip}");
    }
    for &(addr, w, h) in &tex_stats {
        for l in vq_nibble_stats(&dc.bus.vram, addr, w, h) {
            eprintln!("tex-stats {addr:06X} {w}x{h} {l}");
        }
    }
    for (addr, w, h, path) in &tex_b26 {
        let f = tex_b26_sheet(&dc.bus.vram, *addr, *w, *h);
        if let Err(e) = save_png(path, &f) {
            eprintln!("orange-test: {}: {e}", path.display());
            return ExitCode::from(2);
        }
    }
    for (addr, w, h, path) in &tex_candidates {
        let f = tex_candidate_sheet(&dc.bus.vram, *addr, *w, *h);
        if let Err(e) = save_png(path, &f) {
            eprintln!("orange-test: {}: {e}", path.display());
            return ExitCode::from(2);
        }
        eprintln!("tex-candidates {addr:06X} {w}x{h} -> {} ({})", path.display(), CANDIDATES.map(|c| c.0).join(", "));
    }
    if let Some((lo, hi)) = arm_disasm {
        for a in (lo..=hi).step_by(4) {
            let o = a as usize;
            let op = u32::from_le_bytes(dc.bus.aram[o..o + 4].try_into().unwrap());
            eprintln!("arm {a:06X}: {op:08X}  {}", orange_core::aica::arm::cpu::disasm::arm(op, a));
        }
    }
    if let Some(out) = &wav {
        if let Err(e) = std::fs::write(out, orange_test::wav(&sound, orange_core::aica::channel::OUT_RATE as u32)) {
            eprintln!("wav: {}: {e}", out.display());
            return ExitCode::from(2);
        }
        let peak = sound.iter().map(|s| s.unsigned_abs()).max().unwrap_or(0);
        eprintln!("wav: {} frames, peak {peak}, to {}", sound.len() / 2, out.display());
    }
    if let (Some(out), Some(l)) = (&aica_regs, &dc.bus.aica.reg_log) {
        // one write per line: field, side (sh4/arm), address, value, ARM PC; counts to stderr
        let mut text = String::with_capacity(l.writes.len() * 40);
        for &(f, side, a, v, pc) in &l.writes {
            text.push_str(&format!(
                "{f}	{}	{a:08X}	{v:08X}	{pc:08X}
",
                ["sh4", "arm"][side as usize]
            ));
        }
        if let Err(e) = std::fs::write(out, text) {
            eprintln!("aica regs: {}: {e}", out.display());
            return ExitCode::from(2);
        }
        let sh4 = l.writes.iter().filter(|w| w.1 == 0).count();
        eprintln!(
            "aica regs: {} writes ({} logged: sh4 {sh4}, arm {}) to {}",
            l.count,
            l.writes.len(),
            l.writes.len() - sh4,
            out.display()
        );
    }
    if let Some(w) = &dc.bus.aica.arm_watch {
        eprintln!("arm watch {:06X}-{:06X}: {} writes", w.lo, w.hi, w.count);
        for (pc, o, v) in &w.writes {
            eprintln!("arm write {:08X} = {v:08X} by arm pc {pc:08X}", 0x0080_0000 + o);
        }
    }
    if dc.bus.watch.is_some() {
        eprintln!("watch writes: {} in all, {} kept", dc.bus.watch_writes_total, dc.bus.watch_writes.len());
    }
    for (pc, a, v, src) in &dc.bus.watch_writes {
        eprintln!("watch write {a:08X} = {v:08X} by {pc:08X} ({src})");
    }
    if let Some((pc, seen)) = &dc.regs_at {
        for r in seen {
            let rs: Vec<String> = r.iter().map(|v| format!("{v:08X}")).collect();
            println!("regs-at {pc:08X}: {}", rs.join(" "));
        }
    }
    for (pc, (n, v)) in dc.bus.watch_pcs.clone() {
        eprintln!("watch pc {pc:08X} x{n} last {v:08X}");
    }
    if let Some(r) = &dc.pc_ring {
        // first, so a frozen ring is never read as the end of the run
        match r.frozen_by {
            Some((field, rule)) => eprintln!("pcs: FROZEN at field {field} by {rule}, not the end of the run"),
            None => eprintln!("pcs: the last instructions of the run (not frozen)"),
        }
        eprintln!("pcs (frozen at {:08X?}, watch hit {:08X?}):", r.frozen_at, dc.bus.watch_hit);
        let n = r.ring.len();
        for (i, (pc, regs)) in r.ring.iter().enumerate() {
            // on our own programs: the registers in full for the last 8 instructions, R0 before
            // that; on a title PCs only
            match regs {
                Some((sr, regs)) if pcs_full || i + 8 >= n => {
                    let rs: Vec<String> = regs.iter().map(|v| format!("{v:08X}")).collect();
                    eprintln!("pc {pc:08X} sr {sr:08X} r {}", rs.join(" "));
                }
                Some((sr, regs)) => eprintln!("pc {pc:08X} sr {sr:08X} r0 {:08X}", regs[0]),
                None => eprintln!("pc {pc:08X}"),
            }
        }
    }
    if let (Some(path), Some(d)) = (&ta_dump, &dc.bus.ta_dump) {
        // little-endian (address, value) pairs
        let bytes: Vec<u8> = d.iter().flat_map(|(a, v)| a.to_le_bytes().into_iter().chain(v.to_le_bytes())).collect();
        if let Err(e) = std::fs::write(path, bytes) {
            eprintln!("orange-test: {}: {e}", path.display());
            return ExitCode::from(2);
        }
        if trace {
            eprintln!("ta-dump {} writes -> {}", d.len(), path.display());
        }
    }
    if let Some(path) = &shot {
        let f = dc.bus.pvr.scan_out(&dc.bus.vram);
        if let Err(e) = save_png(path, &f) {
            eprintln!("orange-test: {}: {e}", path.display());
            return ExitCode::from(2);
        }
        if trace {
            eprintln!("shot {}x{} -> {}", f.width, f.height, path.display());
        }
    }
    let missing: Vec<&String> = expect.iter().filter(|e| !text.contains(e.as_str())).collect();
    if missing.is_empty() {
        ExitCode::SUCCESS
    } else {
        for m in missing {
            eprintln!("orange-test: the TTY never showed {m:?}");
        }
        ExitCode::from(1)
    }
}

fn usage(why: &str) -> ExitCode {
    eprintln!(
        "orange-test: {why}\nusage: orange-test <disc> [--frames N] [--tty] [--expect TEXT] [--trace] [--bench] [--regs] [--shot PNG] [--ta-dump FILE] [--pcs|--pcs-full|--pcs-exc] [--watch LO-HI[@N]] [--peek ADDR]"
    );
    ExitCode::from(2)
}

/// How a candidate reads texels (fixed lists of 2026-10-20).
#[derive(Clone, Copy)]
enum Cand {
    /// 2 bytes per texel in one encoding.
    Plain(orange_sw::texture::Encoding),
    /// Two texels per 32-bit word: U Y0 V Y1 from the low byte, BT.601.
    Yuv422,
    /// VQ (only plausible with texture word bit 30): a 2048-byte codebook at the address, 256
    /// entries of a 2x2 block of 16-bit texels (twiddled within the block), then one 8-bit index
    /// per 2x2 block. The block shape is the simplest VQ block, not sourced (CLEAN-ROOM); the
    /// 256-entry book follows from the 8-bit index (hypothesis).
    Vq(orange_sw::texture::Encoding),
}

/// The fixed candidate list, decided before looking: the three 16-bit encodings and YUV422, then
/// VQ in the three encodings, each twiddled (EP0725366) and in scan order (for VQ: the order of
/// the indices). Ours; nothing here is a decision.
const CANDIDATES: [(&str, Cand, bool); 14] = {
    use orange_sw::texture::Encoding::*;
    [
        ("1555 tw", Cand::Plain(Argb1555), true),
        ("565 tw", Cand::Plain(Rgb565), true),
        ("4444 tw", Cand::Plain(Argb4444), true),
        ("yuv422 tw", Cand::Yuv422, true),
        ("1555 scan", Cand::Plain(Argb1555), false),
        ("565 scan", Cand::Plain(Rgb565), false),
        ("4444 scan", Cand::Plain(Argb4444), false),
        ("yuv422 scan", Cand::Yuv422, false),
        ("vq1555 tw", Cand::Vq(Argb1555), true),
        ("vq565 tw", Cand::Vq(Rgb565), true),
        ("vq4444 tw", Cand::Vq(Argb4444), true),
        ("vq1555 scan", Cand::Vq(Argb1555), false),
        ("vq565 scan", Cand::Vq(Rgb565), false),
        ("vq4444 scan", Cand::Vq(Argb4444), false),
    ]
};

/// The texture at `addr` (w x h) decoded under each candidate, side by side in `CANDIDATES`
/// order: colour on the top row (alpha forced opaque), alpha as grey on the bottom row (supporting
/// evidence only).
/// Polygons per texture code over a run (counts only; CLEAN-ROOM: word 3's fields are hypotheses).
#[derive(Default)]
struct TexCensus {
    /// Renders seen.
    jobs: u64,
    /// Every render target the title's renders wrote: (FB_W_SOF1 as a 32-bit-area offset, line
    /// stride in bytes, height), for the self-rendered exclusion.
    targets: std::collections::BTreeSet<(u32, u32, u32)>,
    /// Polygons per global word 0 (the polygon type), textured or not.
    types: std::collections::BTreeMap<u32, u64>,
    /// Codes 5 and 6: polygons per (code, word-3 bits 26-21, texture address) (the CLUT bank
    /// question; counts only).
    banks: std::collections::BTreeMap<(u32, u32, u32), u64>,
    /// Codes 5 and 6: per (address, width, height, word-3 bits 31-21), the palette and its format
    /// at the last render that used it (the CLUT test reads the palette the texture was drawn with).
    clut: std::collections::BTreeMap<(u32, u32, u32, u32), Palette>,
    untextured: u64,
    code: [u64; 8],
    bit30: u64,
    bit26: u64,
    /// Each distinct texture: (address, width, height, word-3 bits 31-26) -> polygons using it.
    seen: std::collections::BTreeMap<(u32, u32, u32, u32), u64>,
    /// Each texture's first polygon's first strip: (x, y, u, v) per vertex, up to four.
    first: std::collections::BTreeMap<(u32, u32, u32, u32), Vec<[f32; 4]>>,
    /// The pvrtest TA census, rows T2-T7.
    ta: TaCensus,
    /// `--co-resident A,B`: the pair, and renders drawing A, drawing B, and drawing both.
    pair: Option<(u32, u32)>,
    pair_counts: [u64; 3],
    /// The bit-26 census (2026-10-21, counts only): per distinct texture, the TSP word 2 values
    /// and word-3 bits 25-21 it was drawn with, and the u, v range its vertices use.
    detail: std::collections::BTreeMap<(u32, u32, u32, u32), TexDetail>,
}

/// One texture's word values and u, v range over a run (runtime values, no decode).
#[derive(Default)]
struct TexDetail {
    word2: std::collections::BTreeSet<u32>,
    bits25_21: std::collections::BTreeSet<u32>,
    /// u min, u max, v min, v max over every vertex of every polygon using the texture.
    uv: Option<[f32; 4]>,
}

/// The pvrtest TA census (CLEAN-ROOM, pre-registered 2026-10-21): rows T2-T7 over every render's
/// parsed polygons, counts only. T1 is the TA's own `framing`. Vertex rows cover kind-4 globals'
/// 32-byte vertex layout (not sprites, not bit-6 triangles).
#[derive(Default, Debug, PartialEq)]
struct TaCensus {
    /// T2: vertices, non-finite x/y/z, x in -640..1280 and y in -480..960.
    vertices: u64,
    nonfinite: u64,
    in_box: u64,
    /// T3: strips, and strips of fewer than 3 vertices.
    strips: u64,
    short_strips: u64,
    /// T4: form-00 vertices over the run; form-00 polygons in the last render.
    form00_vertices: u64,
    form00_polys_last: u64,
    /// T5: distinct textures (per render), and those whose span runs past video RAM's 8 MB.
    textures: u64,
    past_vram: u64,
    /// T6: distinct textures with bits 31 and 26 clear that have a neighbour above them, and
    /// those ending at or before it.
    t6_pairs: u64,
    t6_clear: u64,
    /// T7: textured vertices, non-finite u/v, |u| and |v| <= 16.
    uv: u64,
    uv_nonfinite: u64,
    uv_in: u64,
    /// T2' (pre-registered 2026-10-21): off-box vertices, and those whose strip is explained (a
    /// vertex in the box, or a bounding box that intersects it).
    off_box: u64,
    off_box_explained: u64,
    /// Strips with no vertex in the box, and of those, the ones spanning across it.
    wholly_off: u64,
    wholly_off_spanning: u64,
    /// Up to eight unexplained strips' vertices (x, y), runtime values.
    unexplained: Vec<Vec<(f32, f32)>>,
}

impl TaCensus {
    const X: std::ops::RangeInclusive<f32> = -640.0..=1280.0;
    const Y: std::ops::RangeInclusive<f32> = -480.0..=960.0;

    /// T2': a strip's off-box vertices are explained when one of its vertices is in the box or
    /// its bounding box intersects the box. Non-finite vertices are T2's, left out here.
    fn clipped(&mut self, s: &[orange_core::pvr::ta::Vertex]) {
        let fin: Vec<_> = s.iter().filter(|v| v.x.is_finite() && v.y.is_finite() && v.z.is_finite()).collect();
        let inside = |v: &&orange_core::pvr::ta::Vertex| Self::X.contains(&v.x) && Self::Y.contains(&v.y);
        let off = fin.iter().filter(|v| !inside(v)).count() as u64;
        if off == 0 {
            return;
        }
        let any_in = fin.iter().any(inside);
        let (x0, x1) = fin.iter().fold((f32::MAX, f32::MIN), |(a, b), v| (a.min(v.x), b.max(v.x)));
        let (y0, y1) = fin.iter().fold((f32::MAX, f32::MIN), |(a, b), v| (a.min(v.y), b.max(v.y)));
        let spans = x0 <= *Self::X.end() && x1 >= *Self::X.start() && y0 <= *Self::Y.end() && y1 >= *Self::Y.start();
        self.off_box += off;
        if !any_in {
            self.wholly_off += 1;
            self.wholly_off_spanning += spans as u64;
        }
        if any_in || spans {
            self.off_box_explained += off;
        } else if self.unexplained.len() < 8 {
            self.unexplained.push(fin.iter().map(|v| (v.x, v.y)).collect());
        }
    }

    fn add(&mut self, job: &orange_core::pvr::RenderJob) {
        const VRAM: u64 = 8 << 20;
        self.form00_polys_last = 0;
        let mut tex = std::collections::BTreeSet::new();
        for p in &job.polys {
            let w0 = p.words[0];
            if w0 >> 29 == 4 && w0 & 0x40 == 0 {
                let form00 = w0 >> 4 & 3 == 0;
                self.form00_polys_last += form00 as u64;
                for s in &p.strips {
                    self.strips += 1;
                    self.short_strips += (s.len() < 3) as u64;
                    self.clipped(s);
                    for v in s {
                        self.vertices += 1;
                        self.form00_vertices += form00 as u64;
                        if ![v.x, v.y, v.z].iter().all(|c| c.is_finite()) {
                            self.nonfinite += 1;
                        } else if (-640.0..=1280.0).contains(&v.x) && (-480.0..=960.0).contains(&v.y) {
                            self.in_box += 1;
                        }
                        if p.textured {
                            self.uv += 1;
                            if !(v.u.is_finite() && v.v.is_finite()) {
                                self.uv_nonfinite += 1;
                            } else if v.u.abs() <= 16.0 && v.v.abs() <= 16.0 {
                                self.uv_in += 1;
                            }
                        }
                    }
                }
            }
            if p.textured {
                let w = p.words[3];
                tex.insert(((w & 0x1F_FFFF) << 3, 8u32 << (p.words[2] & 7), 8u32 << (p.words[2] >> 3 & 7), w >> 26));
            }
        }
        // a texture's bytes: 16-bit texels (an upper bound for the open 4/8-bit codes), VQ as the
        // codebook plus one index per 2x2 block, a mipmapped one through its full-size level
        let span = |&(addr, w, h, bits): &(u32, u32, u32, u32)| -> u64 {
            let (w, h) = (w as u64, h as u64);
            let body = if bits & 0x10 != 0 { 2048 + w * h / 4 } else { w * h * 2 };
            let mip = if bits & 0x20 != 0 && bits & 0x10 == 0 && w == h { orange_sw::texture::mip_offset(w as u32) as u64 } else { 0 };
            addr as u64 + mip + body
        };
        for t in &tex {
            self.textures += 1;
            self.past_vram += (span(t) > VRAM) as u64;
        }
        let plain: Vec<_> = tex.iter().filter(|t| t.3 & 0x21 == 0).collect();
        let addrs: std::collections::BTreeSet<u32> = tex.iter().map(|t| t.0).collect();
        for t in plain {
            if let Some(&next) = addrs.range(t.0 + 1..).next() {
                self.t6_pairs += 1;
                self.t6_clear += (span(t) <= next as u64) as u64;
            }
        }
    }
}

impl std::fmt::Display for TaCensus {
    fn fmt(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
        write!(
            f,
            "ta census: T2 vertices {} nonfinite {} in-box {} | T3 strips {} short {} | T4 form00 vertices {} form00 polys last render {} | T5 textures {} past-vram {} | T6 pairs {} clear {} | T7 uv {} nonfinite {} in-16 {}",
            self.vertices,
            self.nonfinite,
            self.in_box,
            self.strips,
            self.short_strips,
            self.form00_vertices,
            self.form00_polys_last,
            self.textures,
            self.past_vram,
            self.t6_pairs,
            self.t6_clear,
            self.uv,
            self.uv_nonfinite,
            self.uv_in
        )?;
        write!(
            f,
            "
ta census: T2' off-box {} explained {} | wholly-off strips {} spanning {}",
            self.off_box, self.off_box_explained, self.wholly_off, self.wholly_off_spanning
        )?;
        for s in &self.unexplained {
            write!(
                f,
                "
ta census: T2' unexplained strip {s:?}"
            )?;
        }
        Ok(())
    }
}

impl TexCensus {
    fn add(&mut self, job: &orange_core::pvr::RenderJob) {
        self.jobs += 1;
        self.ta.add(job);
        if let Some((a, b)) = self.pair {
            let drawn = |x: u32| job.polys.iter().any(|p| p.textured && (p.words[3] & 0x1F_FFFF) << 3 == x);
            let (da, db) = (drawn(a), drawn(b));
            self.pair_counts[0] += da as u64;
            self.pair_counts[1] += db as u64;
            self.pair_counts[2] += (da && db) as u64;
        }
        self.targets.insert((job.fb_w_sof1 & 0x007F_FFFF, (job.fb_w_linestride & 0x1FF) * 8, job.height));
        for p in &job.polys {
            *self.types.entry(p.words[0]).or_default() += 1;
            if !p.textured {
                self.untextured += 1;
                continue;
            }
            let w = p.words[3];
            self.code[(w >> 27 & 7) as usize] += 1;
            self.bit30 += (w >> 30 & 1) as u64;
            self.bit26 += (w >> 26 & 1) as u64;
            let key = ((w & 0x1F_FFFF) << 3, 8 << (p.words[2] & 7), 8 << (p.words[2] >> 3 & 7), w >> 26);
            *self.seen.entry(key).or_default() += 1;
            let d = self.detail.entry(key).or_default();
            d.word2.insert(p.words[2]);
            d.bits25_21.insert(w >> 21 & 0x1F);
            for v in p.strips.iter().flatten().filter(|v| v.u.is_finite() && v.v.is_finite()) {
                let r = d.uv.get_or_insert([v.u, v.u, v.v, v.v]);
                *r = [r[0].min(v.u), r[1].max(v.u), r[2].min(v.v), r[3].max(v.v)];
            }
            if matches!(w >> 27 & 7, 5 | 6) {
                *self.banks.entry((w >> 27 & 7, w >> 21 & 0x3F, (w & 0x1F_FFFF) << 3)).or_default() += 1;
                let k = ((w & 0x1F_FFFF) << 3, 8 << (p.words[2] & 7), 8 << (p.words[2] >> 3 & 7), w >> 21);
                self.clut.insert(k, (job.palette_format, job.palette.clone()));
            }
            self.first
                .entry(key)
                .or_insert_with(|| p.strips.first().map_or(Vec::new(), |s| s.iter().take(4).map(|v| [v.x, v.y, v.u, v.v]).collect()));
        }
    }
}

impl std::fmt::Display for TexCensus {
    fn fmt(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
        write!(f, "tex census: untextured {}", self.untextured)?;
        for (i, n) in self.code.iter().enumerate() {
            write!(f, " code{i} {n}")?;
        }
        write!(f, " bit30 {} bit26 {}", self.bit30, self.bit26)
    }
}

fn tex_candidate_sheet(vram: &[u8], addr: u32, w: u32, h: u32) -> orange_core::pvr::Frame {
    use orange_sw::texture::{Encoding, Texture, twiddle};
    let len = vram.len();
    let byte = |at: usize| vram[orange_core::pvr::vram64_to_32(at & (len - 1))] as u32;
    let half = |at: usize| byte(at) | byte(at + 1) << 8;
    let (fw, fh) = (w as usize * CANDIDATES.len(), 2 * h as usize);
    let mut rgba = vec![0u8; fw * fh * 4];
    let a = addr as usize;
    for (c, (_, cand, twiddled)) in CANDIDATES.iter().enumerate() {
        let t = Texture { addr, width: w, height: h, encoding: Encoding::Rgb565, twiddled: *twiddled, vq: false };
        let blocks =
            Texture { addr, width: (w / 2).max(1), height: (h / 2).max(1), encoding: Encoding::Rgb565, twiddled: *twiddled, vq: false };
        for y in 0..h {
            for x in 0..w {
                let px: [u8; 4] = match cand {
                    Cand::Plain(e) => e.decode(half(a + 2 * t.index(x, y) as usize)).map(|v| (v * 255.0).round() as u8),
                    Cand::Yuv422 => {
                        let i = t.index(x, y) as usize;
                        let word = a + 4 * (i / 2);
                        let (uy, vy) = (half(word), half(word + 2));
                        let (u, v) = ((uy & 255) as f32 - 128.0, (vy & 255) as f32 - 128.0);
                        let yv = if i.is_multiple_of(2) { uy >> 8 } else { vy >> 8 } as f32;
                        let k = |v: f32| v.clamp(0.0, 255.0).round() as u8;
                        [k(yv + 1.402 * v), k(yv - 0.344 * u - 0.714 * v), k(yv + 1.772 * u), 255]
                    }
                    Cand::Vq(e) => {
                        let entry = byte(a + 2048 + blocks.index(x / 2, y / 2) as usize) as usize;
                        let k = twiddle(x & 1, y & 1) as usize;
                        e.decode(half(a + 8 * entry + 2 * k)).map(|v| (v * 255.0).round() as u8)
                    }
                };
                let o = ((y as usize) * fw + c * w as usize + x as usize) * 4;
                rgba[o..o + 3].copy_from_slice(&px[..3]);
                rgba[o + 3] = 255;
                let o = ((y as usize + h as usize) * fw + c * w as usize + x as usize) * 4;
                rgba[o..o + 3].fill(px[3]);
                rgba[o + 3] = 255;
            }
        }
    }
    orange_core::pvr::Frame { width: fw, height: fh, rgba }
}

/// The 16-bit texels of a twiddled texture (plain, or VQ: 2x2 blocks, 8-bit twiddled indices).
/// The bit-26 layout test's measure (CLEAN-ROOM, pre-registered 2026-10-21): T0 (twiddled as
/// squares along the longer side, today's reading) against L1 (scan order, rows of w texels), each
/// decoded in 1555, 565 and 4444 and scored by the amended metric's formula over `region` (texel
/// x0..x1, y0..y1, end exclusive; the whole texture when None). An encoding votes for the layout
/// lower by the 1.5x margin (the higher above 0, neither decode degenerate); decisive only when
/// all three vote alike. Counts only; no picture.
fn layout_verdict(vram: &[u8], addr: u32, w: u32, h: u32, region: Option<[u32; 4]>) -> String {
    use orange_sw::texture::{Encoding, Texture};
    let len = vram.len();
    let half = |at: usize| {
        let b = |a: usize| vram[orange_core::pvr::vram64_to_32(a & (len - 1))] as u32;
        b(at) | b(at + 1) << 8
    };
    let [x0, x1, y0, y1] = region.unwrap_or([0, w, 0, h]);
    let (rw, rh) = ((x1 - x0) as usize, (y1 - y0) as usize);
    let texels = |twiddled: bool| -> Vec<u32> {
        let t = Texture { addr, width: w, height: h, encoding: Encoding::Rgb565, twiddled, vq: false };
        (y0..y1).flat_map(|y| (x0..x1).map(move |x| (x, y))).map(|(x, y)| half(addr as usize + 2 * t.index(x, y) as usize)).collect()
    };
    let (t0, l1) = (texels(true), texels(false));
    let rough = |c: &[[f32; 4]]| {
        let d = |i: usize, j: usize| (0..4).map(|k| (c[i][k] - c[j][k]).abs() as f64).sum::<f64>();
        let (mut sum, mut n) = (0.0, 0u64);
        for y in 0..rh {
            for x in 0..rw {
                let i = y * rw + x;
                if x + 1 < rw {
                    sum += d(i, i + 1);
                    n += 1;
                }
                if y + 1 < rh {
                    sum += d(i, i + rw);
                    n += 1;
                }
            }
        }
        if n == 0 { 0.0 } else { sum / n as f64 }
    };
    let degenerate = |c: &[[f32; 4]]| c.iter().all(|p| p[..3] == c[0][..3]) && c.iter().any(|p| p[3] != c[0][3]);
    let mut votes = Vec::new();
    let mut parts = Vec::new();
    for (name, e) in [("1555", Encoding::Argb1555), ("565", Encoding::Rgb565), ("4444", Encoding::Argb4444)] {
        let a: Vec<[f32; 4]> = t0.iter().map(|&v| e.decode(v)).collect();
        let b: Vec<[f32; 4]> = l1.iter().map(|&v| e.decode(v)).collect();
        let (ra, rb) = (rough(&a), rough(&b));
        let (da, db) = (degenerate(&a), degenerate(&b));
        let vote = if da || db {
            None
        } else if rb > 0.0 && ra * 1.5 <= rb {
            Some("T0")
        } else if ra > 0.0 && rb * 1.5 <= ra {
            Some("L1")
        } else {
            None
        };
        parts.push(format!(
            "{name} T0 {ra:.4}{} L1 {rb:.4}{} -> {}",
            if da { " (d)" } else { "" },
            if db { " (d)" } else { "" },
            vote.unwrap_or("-")
        ));
        votes.push(vote);
    }
    let verdict = match votes[0] {
        Some(v) if votes.iter().all(|&o| o == Some(v)) => format!("decisive: {v}"),
        _ => "inconclusive".to_string(),
    };
    format!("{}: {verdict}", parts.join(" | "))
}

/// The standing binary-like filter's measure (CLEAN-ROOM, 2026-10-21): distinct raw 16-bit texel
/// words over the texture, a VQ one expanded through its codebook. Binary-like = at most 2.
fn distinct_words(vram: &[u8], addr: u32, w: u32, h: u32, vq: bool) -> usize {
    texels16(vram, addr, w, h, vq).into_iter().collect::<std::collections::BTreeSet<u32>>().len()
}

fn texels16(vram: &[u8], addr: u32, w: u32, h: u32, vq: bool) -> Vec<u32> {
    use orange_sw::texture::{Encoding, Texture, twiddle};
    let len = vram.len();
    let byte = |at: usize| vram[orange_core::pvr::vram64_to_32(at & (len - 1))] as u32;
    let half = |at: usize| byte(at) | byte(at + 1) << 8;
    let a = addr as usize;
    let t = Texture { addr, width: w, height: h, encoding: Encoding::Rgb565, twiddled: true, vq: false };
    let blocks = Texture { addr, width: (w / 2).max(1), height: (h / 2).max(1), encoding: Encoding::Rgb565, twiddled: true, vq: false };
    let mut out = Vec::with_capacity((w * h) as usize);
    for y in 0..h {
        for x in 0..w {
            out.push(if vq {
                let entry = byte(a + 2048 + blocks.index(x / 2, y / 2) as usize) as usize;
                half(a + 8 * entry + 2 * twiddle(x & 1, y & 1) as usize)
            } else {
                half(a + 2 * t.index(x, y) as usize)
            });
        }
    }
    out
}

/// Pre-registered (2026-10-20; amended 2026-10-21): for each 16-bit
/// encoding, the mean over 4-neighbour pairs of |dR| + |dG| + |dB| + |dA| (0-1 per channel, alpha
/// included); the true encoding should be the smoothest. A candidate whose RGB is constant over the
/// texture while its alpha varies is degenerate: reported, not scored. Identical decodes count as
/// one. Decisive when the lowest is at most 1/1.5 of the next. Counts only; no picture.
fn tex_roughness(vram: &[u8], addr: u32, w: u32, h: u32, vq: bool) -> String {
    use orange_sw::texture::Encoding;
    let t = texels16(vram, addr, w, h, vq);
    let (wu, hu) = (w as usize, h as usize);
    let decodes: Vec<(&str, Vec<[f32; 4]>)> = [("1555", Encoding::Argb1555), ("565", Encoding::Rgb565), ("4444", Encoding::Argb4444)]
        .into_iter()
        .map(|(name, e)| (name, t.iter().map(|&v| e.decode(v)).collect()))
        .collect();
    let rough = |c: &[[f32; 4]]| {
        let d = |i: usize, j: usize| (0..4).map(|k| (c[i][k] - c[j][k]).abs() as f64).sum::<f64>();
        let (mut sum, mut n) = (0.0, 0u64);
        for y in 0..hu {
            for x in 0..wu {
                let i = y * wu + x;
                if x + 1 < wu {
                    sum += d(i, i + 1);
                    n += 1;
                }
                if y + 1 < hu {
                    sum += d(i, i + wu);
                    n += 1;
                }
            }
        }
        if n == 0 { 0.0 } else { sum / n as f64 }
    };
    // RGB constant over the texture while alpha varies: the shape lives in alpha only
    let degenerate = |c: &[[f32; 4]]| c.iter().all(|p| p[..3] == c[0][..3]) && c.iter().any(|p| p[3] != c[0][3]);
    let mut all = Vec::new();
    // (names, R, decode index), degenerate candidates left out
    let mut r: Vec<(String, f64, usize)> = Vec::new();
    let mut any_degenerate = false;
    for (i, (name, c)) in decodes.iter().enumerate() {
        let v = rough(c);
        if degenerate(c) {
            all.push(format!("{name} {v:.4} (degenerate)"));
            any_degenerate = true;
            continue;
        }
        all.push(format!("{name} {v:.4}"));
        // candidates whose decodes are identical count as one (2026-10-20)
        match r.iter_mut().find(|e| decodes[e.2].1 == *c) {
            Some(e) => e.0 = format!("{}={name}", e.0),
            None => r.push((name.to_string(), v, i)),
        }
    }
    r.sort_by(|a, b| a.1.total_cmp(&b.1));
    // a flat texture gives 0 for every encoding, and one candidate left has nothing to compare; any
    // degenerate candidate makes the RGB/alpha split ambiguous, so the texture is not judged (the
    // second amendment, 2026-10-21)
    let verdict = match r.get(1) {
        Some(next) if !any_degenerate && next.1 > 0.0 && r[0].1 * 1.5 <= next.1 => format!("decisive: {}", r[0].0),
        _ => "inconclusive".to_string(),
    };
    format!("{}: {verdict}", all.join(" "))
}

/// The last unimplemented instruction for `--trace`: its PC, and its opcode only inside our own
/// boot-ROM image (physical 0-1FFFFFh); a title's opcodes are never printed (rule of
/// 2026-10-21; CLEAN-ROOM).
fn last_unimplemented(last: Option<(u32, u16)>) -> String {
    match last {
        None => "none".to_string(),
        Some((pc, op)) if pc & 0x1FFF_FFFF < 0x0020_0000 => format!("pc {pc:08X} op {op:04X}"),
        Some((pc, _)) => format!("pc {pc:08X}"),
    }
}

/// A palette entry in 8108h's format (pvr.html: 0 ARGB1555, 1 RGB565, 2 ARGB4444, 3 ARGB8888),
/// as RGBA 0..1.
fn palette_colour(fmt: u32, e: u32) -> [f32; 4] {
    use orange_sw::texture::Encoding::*;
    [Argb1555, Rgb565, Argb4444, Argb8888][(fmt & 3) as usize].decode(e)
}

/// A palette snapshot: the format (8108h) and the 1024 entries.
type Palette = (u32, Vec<u32>);

/// A CLUT candidate: its name, index bits, and the first palette entry from word 3.
type ClutCandidate = (&'static str, u32, fn(u32) -> u32);

/// The locked CLUT candidate list (2026-10-20; grew once, before any image or
/// decode, from the bank count: CLEAN-ROOM).
const CLUT_CANDIDATES: [ClutCandidate; 5] = [
    ("C4-i", 4, |_| 0),
    ("C4-ii", 4, |w3| (w3 >> 21 & 0x3F) * 16 % 1024),
    ("C8-i", 8, |_| 0),
    ("C8-ii", 8, |w3| (w3 >> 21 & 0x3F) * 256 % 1024),
    ("C8-iii", 8, |w3| (w3 >> 25 & 3) * 256),
];

/// The pre-registered smoothness R over the locked 8: the three 16-bit encodings (controls) and the
/// five CLUT candidates (twiddled indices, 4-bit low nibble first, looked up in `palette` from the
/// entry `bank`). Decisive when the lowest is at most 1/1.5 of the next.
fn clut_roughness(vram: &[u8], addr: u32, w: u32, h: u32, w3: u32, fmt: u32, palette: &[u32]) -> String {
    use orange_sw::texture::{Encoding, Texture};
    let len = vram.len();
    let byte = |at: usize| vram[orange_core::pvr::vram64_to_32(at & (len - 1))] as u32;
    let t = Texture { addr, width: w, height: h, encoding: Encoding::Rgb565, twiddled: true, vq: false };
    let (wu, hu) = (w as usize, h as usize);
    let rough = |c: &[[f32; 4]]| {
        let d = |i: usize, j: usize| (0..3).map(|k| (c[i][k] - c[j][k]).abs() as f64).sum::<f64>();
        let (mut sum, mut n) = (0.0, 0u64);
        for y in 0..hu {
            for x in 0..wu {
                let i = y * wu + x;
                if x + 1 < wu {
                    sum += d(i, i + 1);
                    n += 1;
                }
                if y + 1 < hu {
                    sum += d(i, i + wu);
                    n += 1;
                }
            }
        }
        if n == 0 { 0.0 } else { sum / n as f64 }
    };
    let mut r: Vec<(String, f64)> = Vec::new();
    // candidates whose decodes of this texture are identical count as one in the verdict
    // (2026-10-20): (names joined with '=', R, the decode)
    let mut groups: Vec<(String, f64, Vec<[f32; 4]>)> = Vec::new();
    let mut add = |name: &str, c: Vec<[f32; 4]>| {
        let v = rough(&c);
        r.push((name.to_string(), v));
        match groups.iter_mut().find(|g| g.2 == c) {
            Some(g) => g.0 = format!("{}={name}", g.0),
            None => groups.push((name.to_string(), v, c)),
        }
    };
    let raw = texels16(vram, addr, w, h, false);
    for (name, e) in [("1555", Encoding::Argb1555), ("565", Encoding::Rgb565), ("4444", Encoding::Argb4444)] {
        add(name, raw.iter().map(|&v| e.decode(v)).collect());
    }
    for (name, bits, bank) in CLUT_CANDIDATES {
        let base = bank(w3) as usize;
        let mut c = Vec::with_capacity(wu * hu);
        for y in 0..h {
            for x in 0..w {
                let i = t.index(x, y) as usize;
                let idx = if bits == 8 { byte(addr as usize + i) } else { byte(addr as usize + i / 2) >> (4 * (i & 1)) & 15 } as usize;
                c.push(palette_colour(fmt, palette[(base + idx) % 1024]));
            }
        }
        add(name, c);
    }
    let all = r.iter().map(|(n, v)| format!("{n} {v:.4}")).collect::<Vec<_>>().join(" ");
    let mut g: Vec<(String, f64)> = groups.into_iter().map(|(n, v, _)| (n, v)).collect();
    g.sort_by(|a, b| a.1.total_cmp(&b.1));
    let verdict = match g.get(1) {
        Some(next) if next.1 > 0.0 && g[0].1 * 1.5 <= next.1 => format!("decisive: {}", g[0].0),
        _ => "inconclusive".to_string(),
    };
    format!("{all}: {verdict}")
}

/// Counts for 1555 vs. 4444 on a VQ texture (twiddled 2x2 blocks, 8-bit twiddled indices: settled
/// for bit 30). N = bits 15-12 of each decoded texel. Pre-registered: 4444 (N is alpha, edges
/// antialiased) predicts most intermediate N (not 0, not F) on ramps (a 4-neighbour with lower N
/// and one with higher N); 1555 (bits 14-12 are red's top bits) predicts them in flat regions (all
/// neighbours the same N). Supporting only, added before the first run: "plateau
/// edge" (a lower neighbour and none higher, so every other neighbour equal), predicted high under
/// 1555's thin strokes and low under 4444. Counts only; no picture.
fn vq_nibble_stats(vram: &[u8], addr: u32, w: u32, h: u32) -> Vec<String> {
    use orange_sw::texture::{Encoding, Texture, twiddle};
    let len = vram.len();
    let byte = |at: usize| vram[orange_core::pvr::vram64_to_32(at & (len - 1))] as u32;
    let half = |at: usize| byte(at) | byte(at + 1) << 8;
    let a = addr as usize;
    let blocks = Texture { addr, width: (w / 2).max(1), height: (h / 2).max(1), encoding: Encoding::Rgb565, twiddled: true, vq: false };
    let (wu, hu) = (w as usize, h as usize);
    let mut texel = vec![0u32; wu * hu];
    let mut used = [false; 256];
    for y in 0..h {
        for x in 0..w {
            let entry = byte(a + 2048 + blocks.index(x / 2, y / 2) as usize) as usize;
            used[entry] = true;
            texel[y as usize * wu + x as usize] = half(a + 8 * entry + 2 * twiddle(x & 1, y & 1) as usize);
        }
    }
    let n = |i: usize| texel[i] >> 12;
    let mut hist = [0u64; 16];
    let mut joint = std::collections::BTreeMap::<(u32, u32), u64>::new();
    let (mut inter, mut ramp, mut flat, mut plateau) = (0u64, 0u64, 0u64, 0u64);
    for y in 0..hu {
        for x in 0..wu {
            let i = y * wu + x;
            let v = n(i);
            hist[v as usize] += 1;
            *joint.entry((v, texel[i] >> 8 & 15)).or_default() += 1;
            if v == 0 || v == 15 {
                continue;
            }
            inter += 1;
            let mut nb = Vec::with_capacity(4);
            if x > 0 {
                nb.push(n(i - 1));
            }
            if x + 1 < wu {
                nb.push(n(i + 1));
            }
            if y > 0 {
                nb.push(n(i - wu));
            }
            if y + 1 < hu {
                nb.push(n(i + wu));
            }
            if nb.iter().any(|&m| m < v) && nb.iter().any(|&m| m > v) {
                ramp += 1;
            }
            if nb.iter().all(|&m| m == v) {
                flat += 1;
            }
            if nb.iter().any(|&m| m < v) && !nb.iter().any(|&m| m > v) {
                plateau += 1;
            }
        }
    }
    let mut book = [0u64; 16];
    for (e, _) in used.iter().enumerate().filter(|(_, u)| **u) {
        for k in 0..4 {
            book[(half(a + 8 * e + 2 * k) >> 12) as usize] += 1;
        }
    }
    let fr = |k: u64| if inter == 0 { 0.0 } else { k as f64 / inter as f64 };
    let verdict = if inter < 50 {
        "inconclusive (fewer than 50 intermediate texels)"
    } else if fr(ramp) >= 0.5 && fr(flat) < 0.25 {
        "4444's prediction"
    } else if fr(flat) >= 0.5 && fr(ramp) < 0.25 {
        "1555's prediction"
    } else {
        "inconclusive (neither prediction)"
    };
    let joint: Vec<String> = joint.iter().map(|((v, r), c)| format!("{v:X}/{r:X}:{c}")).collect();
    vec![
        format!("N histogram (texels) {hist:?}"),
        format!("N histogram (used codebook entries' texels, {} entries) {book:?}", used.iter().filter(|u| **u).count()),
        format!(
            "intermediate {inter} ramp {ramp} ({:.3}) flat {flat} ({:.3}): {verdict}; plateau edge {plateau} ({:.3}, supporting)",
            fr(ramp),
            fr(flat),
            fr(plateau)
        ),
        format!("joint N/bits11-8 {}", joint.join(" ")),
    ]
}

/// The bit-26 candidates (stated before looking, 2026-10-20): B1 twiddled as a column
/// of squares, B2 twiddled with u and v swapped ("it is also possible to start with the U",
/// EP0725366), B3 scan order, each in 1555, 565 and 4444; B4 4-bit and B5 8-bit indices (low nibble
/// first), twiddled and scan, shown as grey (no palette guessed). A colour row and an alpha row.
fn tex_b26_sheet(vram: &[u8], addr: u32, w: u32, h: u32) -> orange_core::pvr::Frame {
    use orange_sw::texture::{Encoding, twiddle};
    let len = vram.len();
    let byte = |at: usize| vram[orange_core::pvr::vram64_to_32(at & (len - 1))] as u32;
    let half = |at: usize| byte(at) | byte(at + 1) << 8;
    let side = w.min(h);
    // texel index of (x, y) under a layout: 0 twiddled, 1 twiddled transposed, 2 scan
    let index = |layout: u32, x: u32, y: u32| -> u32 {
        if layout == 2 {
            return y * w + x;
        }
        let (blk, bu, bv) = if w >= h { (x / side, x % side, y) } else { (y / side, x, y % side) };
        blk * side * side + if layout == 0 { twiddle(bu, bv) } else { twiddle(bv, bu) }
    };
    enum C {
        Plain(u32, Encoding),
        Idx(u32, u32),
    }
    let mut cols = Vec::new();
    for layout in 0..3 {
        for e in [Encoding::Argb1555, Encoding::Rgb565, Encoding::Argb4444] {
            cols.push(C::Plain(layout, e));
        }
    }
    for bits in [4, 8] {
        for layout in [0, 2] {
            cols.push(C::Idx(layout, bits));
        }
    }
    let (fw, fh) = (w as usize * cols.len(), 2 * h as usize);
    let mut rgba = vec![0u8; fw * fh * 4];
    let a = addr as usize;
    for (c, col) in cols.iter().enumerate() {
        for y in 0..h {
            for x in 0..w {
                let px: [u8; 4] = match col {
                    C::Plain(layout, e) => e.decode(half(a + 2 * index(*layout, x, y) as usize)).map(|v| (v * 255.0).round() as u8),
                    C::Idx(layout, bits) => {
                        let i = index(*layout, x, y) as usize;
                        let g = if *bits == 8 { byte(a + i) } else { (byte(a + i / 2) >> (4 * (i & 1)) & 15) * 17 } as u8;
                        [g, g, g, 255]
                    }
                };
                let o = ((y as usize) * fw + c * w as usize + x as usize) * 4;
                rgba[o..o + 3].copy_from_slice(&px[..3]);
                rgba[o + 3] = 255;
                let o = ((y as usize + h as usize) * fw + c * w as usize + x as usize) * 4;
                rgba[o..o + 3].fill(px[3]);
                rgba[o + 3] = 255;
            }
        }
    }
    orange_core::pvr::Frame { width: fw, height: fh, rgba }
}

fn save_png(path: &std::path::Path, f: &orange_core::pvr::Frame) -> Result<(), Box<dyn std::error::Error>> {
    let mut enc = png::Encoder::new(std::io::BufWriter::new(std::fs::File::create(path)?), f.width as u32, f.height as u32);
    enc.set_color(png::ColorType::Rgba);
    enc.set_depth(png::BitDepth::Eight);
    enc.write_header()?.write_image_data(&f.rgba)?;
    Ok(())
}

fn parse_range(v: &str) -> Option<(u32, u32)> {
    let (lo, hi) = v.split_once('-')?;
    Some((u32::from_str_radix(lo, 16).ok()?, u32::from_str_radix(hi, 16).ok()?))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Our own 128x128 RGBA texture (0-1 per channel): a smooth gradient, a photo-like field
    /// (low-frequency waves plus fine noise), or flat white glyphs on transparent black.
    fn synthetic(kind: &str) -> Vec<[f32; 4]> {
        let mut seed = 0x1234_5678u32;
        let mut noise = move || {
            seed = seed.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
            (seed >> 8) as f32 / (1 << 24) as f32 - 0.5
        };
        let mut out = Vec::new();
        for y in 0..128 {
            for x in 0..128 {
                let (fx, fy) = (x as f32 / 127.0, y as f32 / 127.0);
                out.push(match kind {
                    "gradient" => [1.0, fx, fy, (fx + fy) / 2.0],
                    "photo" => {
                        let w = |a: f32, b: f32, p: f32| 0.5 + 0.35 * (a * fx * 6.3 + b * fy * 6.3 + p).sin();
                        let n = 0.04;
                        [1.0, w(1.3, 0.4, 0.0) + n * noise(), w(0.5, 1.7, 1.0) + n * noise(), w(2.1, 1.1, 2.0) + n * noise()]
                    }
                    "flat" => [1.0, 0.8, 0.4, 0.2],
                    _ => {
                        let on = (x % 16 < 10) && (y % 16 < 12) && ((x / 16 + y / 16) % 3 != 0) && (x % 4 != 1 || y % 16 < 3);
                        if on { [1.0, 1.0, 1.0, 1.0] } else { [0.0, 0.0, 0.0, 0.0] }
                    }
                });
            }
        }
        out
    }

    fn encode(e: &str, [a, r, g, b]: [f32; 4]) -> u32 {
        let q = |v: f32, bits: u32| (v.clamp(0.0, 1.0) * ((1 << bits) - 1) as f32).round() as u32;
        match e {
            "1555" => q(a, 1) << 15 | q(r, 5) << 10 | q(g, 5) << 5 | q(b, 5),
            "565" => q(r, 5) << 11 | q(g, 6) << 5 | q(b, 5),
            _ => q(a, 4) << 12 | q(r, 4) << 8 | q(g, 4) << 4 | q(b, 4),
        }
    }

    /// Writes a twiddled 128x128 texture at `addr` (64-bit area) in video RAM.
    fn upload(vram: &mut [u8], addr: u32, texels: &[u32]) {
        let t = orange_sw::texture::Texture {
            addr,
            width: 128,
            height: 128,
            encoding: orange_sw::texture::Encoding::Rgb565,
            twiddled: true,
            vq: false,
        };
        for y in 0..128u32 {
            for x in 0..128u32 {
                let at = (addr + 2 * t.index(x, y)) as usize;
                let v = texels[(y * 128 + x) as usize];
                vram[orange_core::pvr::vram64_to_32(at)] = v as u8;
                vram[orange_core::pvr::vram64_to_32(at + 1)] = (v >> 8) as u8;
            }
        }
    }

    #[test]
    fn the_vq_roughness_control_picks_the_true_encoding() {
        // the code-2 control (pre-registered 2026-10-21): our own 32x32 VQ textures, one codebook
        // entry per 2x2 block (256 blocks), from smooth fields, in each candidate format; the metric
        // must pick each true format with the 1.5x margin
        use orange_sw::texture::{Encoding, Texture, twiddle};
        let addr = 0x10_0000u32;
        let blocks = Texture { addr, width: 16, height: 16, encoding: Encoding::Rgb565, twiddled: true, vq: false };
        for kind in ["gradient", "photo"] {
            let field = synthetic(kind);
            let px = |x: u32, y: u32| field[(4 * y * 128 + 4 * x) as usize];
            for e in ["1555", "565", "4444"] {
                let mut vram = vec![0u8; 8 << 20];
                let put = |vram: &mut Vec<u8>, at: u32, b: u8| vram[orange_core::pvr::vram64_to_32(at as usize)] = b;
                for by in 0..16u32 {
                    for bx in 0..16u32 {
                        let k = by * 16 + bx;
                        for (dx, dy) in [(0, 0), (1, 0), (0, 1), (1, 1)] {
                            let v = encode(e, px(2 * bx + dx, 2 * by + dy));
                            let at = addr + 8 * k + 2 * twiddle(dx, dy);
                            put(&mut vram, at, v as u8);
                            put(&mut vram, at + 1, (v >> 8) as u8);
                        }
                        put(&mut vram, addr + 2048 + blocks.index(bx, by), k as u8);
                    }
                }
                let r = tex_roughness(&vram, addr, 32, 32, true);
                println!("vq control {kind} as {e}: {r}");
                assert!(r.ends_with(&format!("decisive: {e}")), "{kind} as {e}: {r}");
            }
        }
    }

    #[test]
    fn an_alpha_shape_over_flat_colour_never_gives_a_wrong_verdict() {
        // the amendments' control (pre-registered 2026-10-21): one colour, the structure only in
        // alpha (a 1-bit shape as 1555, a 4-bit shape as 4444), plain and VQ; every verdict must be
        // inconclusive (the second amendment: a degenerate candidate means no judgement)
        use orange_sw::texture::{Encoding, Texture, twiddle};
        let shape = synthetic("glyphs");
        let ramp = synthetic("gradient");
        type Alpha = fn([f32; 4], [f32; 4]) -> f32;
        let cases: [(&str, Alpha); 2] = [("1555", |s, _| s[0]), ("4444", |s, g| s[0] * g[1])];
        for (e, alpha) in cases {
            let px = |i: usize| encode(e, [alpha(shape[i], ramp[i]), 0.9, 0.3, 0.55]);
            // plain 128x128
            let mut vram = vec![0u8; 8 << 20];
            let texels: Vec<u32> = (0..128 * 128).map(px).collect();
            upload(&mut vram, 0x10_0000, &texels);
            let r = tex_roughness(&vram, 0x10_0000, 128, 128, false);
            println!("alpha-shape control plain as {e}: {r}");
            assert!(r.ends_with("inconclusive"), "plain {e}: {r}");
            // VQ 32x32, one codebook entry per 2x2 block
            let mut vram = vec![0u8; 8 << 20];
            let addr = 0x10_0000u32;
            let blocks = Texture { addr, width: 16, height: 16, encoding: Encoding::Rgb565, twiddled: true, vq: false };
            let put = |vram: &mut Vec<u8>, at: u32, b: u8| vram[orange_core::pvr::vram64_to_32(at as usize)] = b;
            for by in 0..16u32 {
                for bx in 0..16u32 {
                    let k = by * 16 + bx;
                    for (dx, dy) in [(0, 0), (1, 0), (0, 1), (1, 1)] {
                        let v = px((4 * (2 * by + dy) * 128 + 4 * (2 * bx + dx)) as usize);
                        let at = addr + 8 * k + 2 * twiddle(dx, dy);
                        put(&mut vram, at, v as u8);
                        put(&mut vram, at + 1, (v >> 8) as u8);
                    }
                    put(&mut vram, addr + 2048 + blocks.index(bx, by), k as u8);
                }
            }
            let r = tex_roughness(&vram, addr, 32, 32, true);
            println!("alpha-shape control vq as {e}: {r}");
            assert!(r.ends_with("inconclusive"), "vq {e}: {r}");
        }
    }

    #[test]
    fn the_clut_control_picks_the_true_width_and_bank() {
        // the control (2026-10-20): our own indexed textures (indices from a smooth
        // field, twiddled) in our own palettes, every other palette entry a scattered colour; it
        // must pick the true width and bank decisively, and tell (ii) from (iii) apart
        fn scatter(k: usize) -> u32 {
            (k as u32).wrapping_mul(2_654_435_761) | 0xFF00_0000
        }
        let ramp = |k: usize, n: usize| {
            let f = k as f32 / (n - 1) as f32;
            let q = |v: f32| (v * 255.0).round() as u32;
            0xFF00_0000 | q(f) << 16 | q(1.0 - f) << 8 | q(0.5 + 0.4 * (f * 6.0).sin())
        };
        // (index bits, word 3, the bank the true candidate reads, its name); the (i) cases set bank
        // bits, so (i) must win against candidates that read elsewhere
        let cases = [
            (4, 5u32 << 21, 80, "C4-ii"),
            (4, 5 << 21, 0, "C4-i"),
            // bits 26-21 = 00h: the candidates reading the same entries decode identically and
            // count as one (2026-10-20)
            (4, 0, 0, "C4-i=C4-ii"),
            (8, 0, 0, "C8-i=C8-ii=C8-iii"),
            // bits 26-21 = 21h: (ii) bank 1, (iii) bank 2
            (8, 0x21 << 21, 0, "C8-i"),
            // bits 26-21 = 01h: (ii) bank 1, (iii) bank 0
            (8, 1 << 21, 256, "C8-ii"),
            // bits 26-21 = 20h: (iii) bank 2, (ii) bank 0
            (8, 0x20 << 21, 512, "C8-iii"),
        ];
        for (bits, w3, bank, want) in cases {
            let n = 1usize << bits;
            let mut palette: Vec<u32> = (0..1024).map(scatter).collect();
            for k in 0..n {
                palette[bank + k] = ramp(k, n);
            }
            // VRAM beyond the texture holds other data, not zeros (a zero tail would flatter the
            // 16-bit controls, which read four times a 4-bit texture's bytes)
            let mut vram: Vec<u8> = (0..8usize << 20).map(|k| (k as u32).wrapping_mul(2_246_822_519).rotate_left(13) as u8).collect();
            let t = orange_sw::texture::Texture {
                addr: 0x10_0000,
                width: 128,
                height: 128,
                encoding: orange_sw::texture::Encoding::Rgb565,
                twiddled: true,
                vq: false,
            };
            for y in 0..128u32 {
                for x in 0..128u32 {
                    let f = 0.5 + 0.45 * ((x as f32 / 20.0).sin() * (y as f32 / 27.0).cos());
                    let idx = ((f * (n - 1) as f32).round() as u32).min(n as u32 - 1);
                    let i = t.index(x, y) as usize;
                    if bits == 8 {
                        vram[orange_core::pvr::vram64_to_32(0x10_0000 + i)] = idx as u8;
                    } else {
                        let at = orange_core::pvr::vram64_to_32(0x10_0000 + i / 2);
                        let s = 4 * (i & 1);
                        vram[at] = vram[at] & !(15 << s) | (idx as u8) << s;
                    }
                }
            }
            for fmt in [1, 3] {
                let pal: Vec<u32> = if fmt == 3 {
                    palette.clone()
                } else {
                    // the same colours as RGB565 entries
                    palette.iter().map(|&c| (c >> 19 & 31) << 11 | (c >> 10 & 63) << 5 | (c >> 3 & 31)).collect()
                };
                let r = clut_roughness(&vram, 0x10_0000, 128, 128, w3, fmt, &pal);
                println!("clut control {want} format {fmt}: {r}");
                assert!(r.ends_with(&format!("decisive: {want}")), "{want} format {fmt}: {r}");
            }
        }
    }

    #[test]
    fn the_ta_census_counts_our_own_job() {
        // our own render job: a form-00 untextured strip of 4 (one vertex off-screen), a strip of
        // 2, and two plain 8x8 textures 64 bytes apart (128 bytes each: the first overlaps the
        // second) plus one whose span runs past 8 MB
        use orange_core::pvr::{
            RenderJob,
            ta::{Poly, Vertex},
        };
        let v = |x: f32, y: f32| Vertex { x, y, z: 1.0, ..Default::default() };
        let tex = |addr: u32| Poly {
            words: [0x8080_002A, 0, 0, addr >> 3],
            textured: true,
            strips: vec![vec![Vertex { u: 0.5, v: 20.0, ..v(1.0, 1.0) }; 3]],
            ..Default::default()
        };
        let job = RenderJob {
            polys: vec![
                Poly {
                    words: [0x8080_0002, 0, 0, 0],
                    strips: vec![vec![v(0.0, 0.0), v(9.0, 0.0), v(0.0, 9.0), v(5000.0, 9.0)], vec![v(0.0, 0.0), v(1.0, 1.0)]],
                    ..Default::default()
                },
                tex(0x10_0000),
                tex(0x10_0040),
                tex(0x7F_FFC0),
            ],
            ..Default::default()
        };
        let mut c = TaCensus::default();
        c.add(&job);
        assert_eq!((c.vertices, c.in_box, c.strips, c.short_strips, c.form00_vertices, c.form00_polys_last), (15, 14, 5, 1, 6, 1));
        assert_eq!((c.textures, c.past_vram, c.t6_pairs, c.t6_clear), (3, 1, 2, 1));
        assert_eq!((c.uv, c.uv_nonfinite, c.uv_in), (9, 0, 0));
        // T2': the one off-box vertex (x 5000) shares its strip with in-box ones
        assert_eq!((c.off_box, c.off_box_explained, c.wholly_off, c.wholly_off_spanning), (1, 1, 0, 0));
        // a wholly off-box strip spanning the box, and one beside it (unexplained)
        let mut c = TaCensus::default();
        c.clipped(&[v(-5000.0, 0.0), v(5000.0, 0.0), v(0.0, -5000.0)]);
        c.clipped(&[v(5000.0, 0.0), v(6000.0, 0.0), v(5000.0, 10.0)]);
        assert_eq!((c.off_box, c.off_box_explained, c.wholly_off, c.wholly_off_spanning), (6, 3, 2, 1));
        assert_eq!(c.unexplained, vec![vec![(5000.0, 0.0), (6000.0, 0.0), (5000.0, 10.0)]]);
    }

    /// The size-matched control (CLEAN-ROOM, pre-registered 2026-10-21, 411a5ab): an experiment,
    /// not a gate. Prints every R and verdict, and the per-size tallies; asserts nothing.
    #[test]
    #[ignore]
    fn size_matched_control() {
        use orange_sw::texture::{Encoding, Texture, twiddle};
        let addr = 0x10_0000u32;
        let put = |vram: &mut Vec<u8>, at: u32, b: u8| vram[orange_core::pvr::vram64_to_32(at as usize)] = b;
        let put16 = |vram: &mut Vec<u8>, at: u32, v: u32| {
            put(vram, at, v as u8);
            put(vram, at + 1, (v >> 8) as u8);
        };
        let shape = |w: u32, h: u32| Texture { addr, width: w, height: h, encoding: Encoding::Rgb565, twiddled: true, vq: false };
        type Variant<'a> = (&'a str, Box<dyn Fn(u32, u32) -> [f32; 4] + 'a>);
        for (w, h) in [(8u32, 8u32), (16, 16), (32, 32), (32, 64)] {
            for form in ["plain", "vq"] {
                for e in ["1555", "565", "4444"] {
                    let (mut right, mut wrong, mut inc, mut merged) = (0, 0, 0, 0);
                    for kind in ["gradient", "photo", "glyphs"] {
                        let src = synthetic(kind);
                        let variants: [Variant; 5] = [
                            ("sub", Box::new(|x, y| src[((y * 128 / h) * 128 + x * 128 / w) as usize])),
                            ("crop0,0", Box::new(|x, y| src[(y * 128 + x) as usize])),
                            ("crop64,0", Box::new(|x, y| src[(y * 128 + x + 64) as usize])),
                            ("crop0,64", Box::new(|x, y| src[((y + 64) * 128 + x) as usize])),
                            ("crop64,64", Box::new(|x, y| src[((y + 64) * 128 + x + 64) as usize])),
                        ];
                        for (vname, px) in &variants {
                            let mut vram = vec![0u8; 8 << 20];
                            if form == "plain" {
                                let t = shape(w, h);
                                for y in 0..h {
                                    for x in 0..w {
                                        put16(&mut vram, addr + 2 * t.index(x, y), encode(e, px(x, y)));
                                    }
                                }
                            } else {
                                // blocks in raster order, each its four texels in true colour
                                let (bw, bh) = (w / 2, h / 2);
                                let block =
                                    |bx: u32, by: u32| [(0, 0), (1, 0), (0, 1), (1, 1)].map(|(dx, dy)| px(2 * bx + dx, 2 * by + dy));
                                let all: Vec<[[f32; 4]; 4]> =
                                    (0..bh).flat_map(|by| (0..bw).map(move |bx| (bx, by))).map(|(bx, by)| block(bx, by)).collect();
                                let book: Vec<[[f32; 4]; 4]> =
                                    if all.len() <= 256 { all.clone() } else { all.iter().step_by(2).take(256).copied().collect() };
                                let dist = |a: &[[f32; 4]; 4], b: &[[f32; 4]; 4]| -> f32 {
                                    (0..4).map(|i| (0..4).map(|c| (a[i][c] - b[i][c]).abs()).sum::<f32>()).sum()
                                };
                                for (k, entry) in book.iter().enumerate() {
                                    for (i, (dx, dy)) in [(0, 0), (1, 0), (0, 1), (1, 1)].into_iter().enumerate() {
                                        put16(&mut vram, addr + 8 * k as u32 + 2 * twiddle(dx, dy), encode(e, entry[i]));
                                    }
                                }
                                let idx = shape(bw, bh);
                                for by in 0..bh {
                                    for bx in 0..bw {
                                        let b = &all[(by * bw + bx) as usize];
                                        let k = if all.len() <= 256 {
                                            (by * bw + bx) as usize
                                        } else {
                                            // the least distance, ties to the lowest entry
                                            (0..book.len())
                                                .fold(0, |best, k| if dist(b, &book[k]) < dist(b, &book[best]) { k } else { best })
                                        };
                                        put(&mut vram, addr + 2048 + idx.index(bx, by), k as u8);
                                    }
                                }
                            }
                            let r = tex_roughness(&vram, addr, w, h, form == "vq");
                            println!("size-matched {w}x{h} {form} {kind} {vname} as {e}: {r}");
                            // a merged verdict (identical decodes, "a=b") is neither uniquely right nor
                            // a wrong single format: counted apart
                            match r.rsplit_once("decisive: ").map(|(_, v)| v) {
                                Some(v) if v == e => right += 1,
                                Some(v) if v.contains('=') => merged += 1,
                                Some(_) => wrong += 1,
                                None => inc += 1,
                            }
                        }
                    }
                    println!(
                        "size-matched tally {w}x{h} {form} {e}: correct {right} wrong {wrong} inconclusive {inc} merged {merged} of 15"
                    );
                }
            }
        }
    }

    /// Round 2's content (CLEAN-ROOM, pre-registered 2026-10-21 with this code, before any run):
    /// a `w` x `h` RGBA texture of `kind` (0 gradient, 1 waves, 2 blobs, 3 value noise: in scope;
    /// 4 binary: out of scope), instance `inst`, generated at the size, from a seeded LCG.
    fn fresh(kind: u32, inst: u32, size_index: u32, w: u32, h: u32) -> Vec<[f32; 4]> {
        let mut seed = 0x2026_1021u32 ^ kind << 16 ^ inst << 8 ^ size_index;
        let mut r = move || {
            seed = seed.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
            (seed >> 8) as f32 / (1 << 24) as f32
        };
        let tau = std::f32::consts::TAU;
        let at = |x: u32, y: u32| (x as f32 / (w - 1) as f32, y as f32 / (h - 1) as f32);
        let mut out = Vec::with_capacity((w * h) as usize);
        match kind {
            0 => {
                let (c0, c1, th) = ([r(), r(), r()], [r(), r(), r()], r() * tau);
                for y in 0..h {
                    for x in 0..w {
                        let (fx, fy) = at(x, y);
                        let t = (0.5 + std::f32::consts::FRAC_1_SQRT_2 * ((fx - 0.5) * th.cos() + (fy - 0.5) * th.sin())).clamp(0.0, 1.0);
                        out.push([1.0, c0[0] + (c1[0] - c0[0]) * t, c0[1] + (c1[1] - c0[1]) * t, c0[2] + (c1[2] - c0[2]) * t]);
                    }
                }
            }
            1 => {
                // per channel, three (a, b, phase): a, b in -3..3 cycles across the texture
                let waves: Vec<[f32; 3]> = (0..9).map(|_| [r() * 6.0 - 3.0, r() * 6.0 - 3.0, r() * tau]).collect();
                for y in 0..h {
                    for x in 0..w {
                        let (fx, fy) = at(x, y);
                        let ch = |c: usize| {
                            0.5 + waves[3 * c..3 * c + 3].iter().map(|[a, b, p]| 0.15 * (tau * (a * fx + b * fy) + p).sin()).sum::<f32>()
                        };
                        let (cr, cg, cb) = (ch(0), ch(1), ch(2));
                        out.push([1.0, cr + 0.03 * (r() - 0.5), cg + 0.03 * (r() - 0.5), cb + 0.03 * (r() - 0.5)]);
                    }
                }
            }
            2 => {
                let bg = [r(), r(), r()];
                let blobs: Vec<([f32; 2], f32, [f32; 3])> = (0..3).map(|_| ([r(), r()], 0.1 + 0.3 * r(), [r(), r(), r()])).collect();
                for y in 0..h {
                    for x in 0..w {
                        let (fx, fy) = at(x, y);
                        let mut c = bg;
                        for ([cx, cy], sg, col) in &blobs {
                            let k = (-((fx - cx).powi(2) + (fy - cy).powi(2)) / (2.0 * sg * sg)).exp();
                            for i in 0..3 {
                                c[i] += (col[i] - c[i]) * k;
                            }
                        }
                        out.push([1.0, c[0], c[1], c[2]]);
                    }
                }
            }
            3 => {
                let grid: Vec<[f32; 3]> = (0..25).map(|_| [r(), r(), r()]).collect();
                for y in 0..h {
                    for x in 0..w {
                        let (fx, fy) = at(x, y);
                        let (gx, gy) = (fx * 4.0, fy * 4.0);
                        let (ix, iy) = ((gx as usize).min(3), (gy as usize).min(3));
                        let (tx, ty) = (gx - ix as f32, gy - iy as f32);
                        let g = |i: usize, j: usize| grid[j * 5 + i];
                        let mut c = [0.0; 3];
                        for (i, v) in c.iter_mut().enumerate() {
                            let top = g(ix, iy)[i] * (1.0 - tx) + g(ix + 1, iy)[i] * tx;
                            let bot = g(ix, iy + 1)[i] * (1.0 - tx) + g(ix + 1, iy + 1)[i] * tx;
                            *v = top * (1.0 - ty) + bot * ty;
                        }
                        out.push([1.0, c[0], c[1], c[2]]);
                    }
                }
            }
            _ => {
                let col = [r(), r(), r()];
                let rects: Vec<[f32; 4]> = (0..3)
                    .map(|_| {
                        let (sw, sh) = (0.1 + 0.4 * r(), 0.1 + 0.4 * r());
                        let (x0, y0) = (r() * (1.0 - sw), r() * (1.0 - sh));
                        [x0, y0, x0 + sw, y0 + sh]
                    })
                    .collect();
                for y in 0..h {
                    for x in 0..w {
                        let (fx, fy) = at(x, y);
                        let on = rects.iter().any(|[x0, y0, x1, y1]| (*x0..=*x1).contains(&fx) && (*y0..=*y1).contains(&fy));
                        out.push(if on { [1.0, col[0], col[1], col[2]] } else { [0.0; 4] });
                    }
                }
            }
        }
        out
    }

    /// Video RAM holding `px` (w x h, true colour) encoded as `e`, plain (twiddled) or VQ, at
    /// 100000h; the VQ codebook as the size-matched control's round 1 (CLEAN-ROOM).
    fn control_vram(w: u32, h: u32, vq: bool, e: &str, px: &dyn Fn(u32, u32) -> [f32; 4]) -> Vec<u8> {
        use orange_sw::texture::{Encoding, Texture, twiddle};
        let addr = 0x10_0000u32;
        let mut vram = vec![0u8; 8 << 20];
        let put16 = |vram: &mut Vec<u8>, at: u32, v: u32| {
            vram[orange_core::pvr::vram64_to_32(at as usize)] = v as u8;
            vram[orange_core::pvr::vram64_to_32(at as usize + 1)] = (v >> 8) as u8;
        };
        let shape = |w: u32, h: u32| Texture { addr, width: w, height: h, encoding: Encoding::Rgb565, twiddled: true, vq: false };
        if !vq {
            let t = shape(w, h);
            for y in 0..h {
                for x in 0..w {
                    put16(&mut vram, addr + 2 * t.index(x, y), encode(e, px(x, y)));
                }
            }
            return vram;
        }
        let (bw, bh) = (w / 2, h / 2);
        let quad = [(0, 0), (1, 0), (0, 1), (1, 1)];
        let all: Vec<[[f32; 4]; 4]> = (0..bh)
            .flat_map(|by| (0..bw).map(move |bx| (bx, by)))
            .map(|(bx, by)| quad.map(|(dx, dy)| px(2 * bx + dx, 2 * by + dy)))
            .collect();
        let book: Vec<[[f32; 4]; 4]> = if all.len() <= 256 { all.clone() } else { all.iter().step_by(2).take(256).copied().collect() };
        let dist =
            |a: &[[f32; 4]; 4], b: &[[f32; 4]; 4]| -> f32 { (0..4).map(|i| (0..4).map(|c| (a[i][c] - b[i][c]).abs()).sum::<f32>()).sum() };
        for (k, entry) in book.iter().enumerate() {
            for (i, (dx, dy)) in quad.into_iter().enumerate() {
                put16(&mut vram, addr + 8 * k as u32 + 2 * twiddle(dx, dy), encode(e, entry[i]));
            }
        }
        let idx = shape(bw, bh);
        for by in 0..bh {
            for bx in 0..bw {
                let b = &all[(by * bw + bx) as usize];
                // one entry per block, or (more than 256 blocks) the least distance, ties to the lowest
                let k = if all.len() <= 256 {
                    (by * bw + bx) as usize
                } else {
                    (0..book.len()).fold(0, |best, k| if dist(b, &book[k]) < dist(b, &book[best]) { k } else { best })
                };
                vram[orange_core::pvr::vram64_to_32((addr + 2048 + idx.index(bx, by)) as usize)] = k as u8;
            }
        }
        vram
    }

    /// The size-matched control, round 2 (CLEAN-ROOM, pre-registered 2026-10-21 with this code):
    /// an experiment, not a gate. Prints every R and verdict and the tallies, the out-of-scope
    /// binary content apart; asserts nothing.
    #[test]
    #[ignore]
    fn size_matched_round2() {
        for (si, (w, h)) in [(8u32, 8u32), (16, 16), (32, 32), (32, 64)].into_iter().enumerate() {
            for vq in [false, true] {
                let form = if vq { "vq" } else { "plain" };
                for e in ["1555", "565", "4444"] {
                    // [in scope, binary]: (correct, wrong, inconclusive, merged)
                    let mut t = [[0u32; 4]; 2];
                    for kind in 0..5u32 {
                        let name = ["gradient", "waves", "blobs", "valuenoise", "binary"][kind as usize];
                        for inst in 0..5u32 {
                            let tex = fresh(kind, inst, si as u32, w, h);
                            let vram = control_vram(w, h, vq, e, &|x, y| tex[(y * w + x) as usize]);
                            let r = tex_roughness(&vram, 0x10_0000, w, h, vq);
                            println!("round2 {w}x{h} {form} {name} {inst} as {e}: {r}");
                            let slot = &mut t[(kind == 4) as usize];
                            match r.rsplit_once("decisive: ").map(|(_, v)| v) {
                                Some(v) if v == e => slot[0] += 1,
                                Some(v) if v.contains('=') => slot[3] += 1,
                                Some(_) => slot[1] += 1,
                                None => slot[2] += 1,
                            }
                        }
                    }
                    let [a, b] = t;
                    println!(
                        "round2 tally {w}x{h} {form} {e}: in scope correct {} wrong {} inconclusive {} merged {} of 20 | binary (out of scope) correct {} wrong {} inconclusive {} merged {} of 5",
                        a[0], a[1], a[2], a[3], b[0], b[1], b[2], b[3]
                    );
                }
            }
        }
    }

    /// The binary-like filter's validation (CLEAN-ROOM, pre-registered 2026-10-21): round 2's
    /// content through the same path; binary must count at most 2, in scope more than 2. Prints
    /// the counts; asserts nothing (an experiment, reported).
    #[test]
    #[ignore]
    fn binary_filter_validation() {
        for (si, (w, h)) in [(8u32, 8u32), (16, 16), (32, 32), (32, 64)].into_iter().enumerate() {
            for vq in [false, true] {
                for e in ["1555", "565", "4444"] {
                    let mut counts = [Vec::new(), Vec::new()];
                    for kind in 0..5u32 {
                        for inst in 0..5u32 {
                            let tex = fresh(kind, inst, si as u32, w, h);
                            let vram = control_vram(w, h, vq, e, &|x, y| tex[(y * w + x) as usize]);
                            counts[(kind == 4) as usize].push(distinct_words(&vram, 0x10_0000, w, h, vq));
                        }
                    }
                    let [ins, bin] = counts;
                    println!(
                        "filter {w}x{h} {} {e}: in scope min {} (<= 2: {}) | binary max {} (> 2: {}) {:?}",
                        if vq { "vq" } else { "plain" },
                        ins.iter().min().unwrap(),
                        ins.iter().filter(|&&n| n <= 2).count(),
                        bin.iter().max().unwrap(),
                        bin.iter().filter(|&&n| n > 2).count(),
                        bin
                    );
                }
            }
        }
    }

    /// The bit-26 layout control (CLEAN-ROOM, pre-registered 2026-10-21 with this code): round 2's
    /// recipe at the title sizes, stored as T0 and as L1; an experiment, not a gate. Prints every
    /// verdict and the tallies, the out-of-scope binary content apart; asserts nothing.
    #[test]
    #[ignore]
    fn layout_control() {
        use orange_sw::texture::{Encoding, Texture};
        let addr = 0x10_0000u32;
        let sizes = [(64u32, 512u32), (64, 256), (128, 256), (32, 256), (128, 512), (1024, 8), (256, 512)];
        for (i, (w, h)) in sizes.into_iter().enumerate() {
            for truth in ["T0", "L1"] {
                let t = Texture { addr, width: w, height: h, encoding: Encoding::Rgb565, twiddled: truth == "T0", vq: false };
                for e in ["1555", "565", "4444"] {
                    // [in scope, binary]: (correct, wrong, inconclusive)
                    let mut tally = [[0u32; 3]; 2];
                    for kind in 0..5u32 {
                        let name = ["gradient", "waves", "blobs", "valuenoise", "binary"][kind as usize];
                        for inst in 0..5u32 {
                            let tex = fresh(kind, inst, 10 + i as u32, w, h);
                            let mut vram = vec![0u8; 8 << 20];
                            for y in 0..h {
                                for x in 0..w {
                                    let v = encode(e, tex[(y * w + x) as usize]);
                                    let at = (addr + 2 * t.index(x, y)) as usize;
                                    vram[orange_core::pvr::vram64_to_32(at)] = v as u8;
                                    vram[orange_core::pvr::vram64_to_32(at + 1)] = (v >> 8) as u8;
                                }
                            }
                            let r = layout_verdict(&vram, addr, w, h, None);
                            println!("layout {w}x{h} truth {truth} {name} {inst} as {e}: {r}");
                            let slot = &mut tally[(kind == 4) as usize];
                            match r.rsplit_once("decisive: ").map(|(_, v)| v) {
                                Some(v) if v == truth => slot[0] += 1,
                                Some(_) => slot[1] += 1,
                                None => slot[2] += 1,
                            }
                        }
                    }
                    let [a, b] = tally;
                    println!(
                        "layout tally {w}x{h} truth {truth} {e}: in scope correct {} wrong {} inconclusive {} of 20 | binary (out of scope) correct {} wrong {} inconclusive {} of 5",
                        a[0], a[1], a[2], b[0], b[1], b[2]
                    );
                }
            }
        }
    }

    #[test]
    fn the_roughness_control_picks_the_true_encoding() {
        // the control (2026-10-20): decisive and right on gradients and photo-like
        // fields, allowed to be inconclusive on flat glyphs
        let mut vram = vec![0u8; 8 << 20];
        for kind in ["gradient", "photo", "glyphs", "flat"] {
            let tex = synthetic(kind);
            for e in ["1555", "565", "4444"] {
                let texels: Vec<u32> = tex.iter().map(|&c| encode(e, c)).collect();
                upload(&mut vram, 0x10_0000, &texels);
                let r = tex_roughness(&vram, 0x10_0000, 128, 128, false);
                println!("control {kind} as {e}: {r}");
                if kind == "flat" {
                    assert!(r.ends_with("inconclusive"), "{kind} as {e}: {r}");
                } else if kind != "glyphs" {
                    assert!(r.ends_with(&format!("decisive: {e}")), "{kind} as {e}: {r}");
                } else {
                    assert!(r.ends_with("inconclusive") || r.ends_with(&format!("decisive: {e}")), "{kind} as {e}: {r}");
                }
            }
        }
    }
}
