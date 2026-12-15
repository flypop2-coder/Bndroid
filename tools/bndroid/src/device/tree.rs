//! Only inspect firmware metadata. Do not export boot arguments, entropy,
//! identifiers, or vendor ramdisk contents.
use anyhow::{Context, Result, bail, ensure};
use bndr_platform::fdt::{
    Fdt, FdtError, MAX_FDT_SIZE,
    board::{Board, virt_transports},
};
use serde_json::{Value, json};
use std::{
    fs::File,
    io::{Read, Seek, SeekFrom},
    path::Path,
};

const TABLE: [u8; 4] = 0xd7b7ab1eu32.to_be_bytes();
const MAX_TOTAL: usize = 128 << 20;
const MAX_COUNT: usize = 512;

fn field(data: &[u8], at: usize) -> Result<[u8; 4]> {
    Ok(data.get(at..at + 4).context("镜像头不完整")?.try_into()?)
}

fn be(data: &[u8], at: usize) -> Result<usize> {
    Ok(u32::from_be_bytes(field(data, at)?) as usize)
}

fn trees(file: &mut File, len: usize) -> Result<(String, Vec<u8>)> {
    let mut header = [0u8; 2128];
    file.read_exact(&mut header[..8])?;
    let (kind, start, size) = if &header[..8] == b"VNDRBOOT" {
        file.read_exact(&mut header[8..])?;
        let le =
            |offset| -> Result<usize> { Ok(u32::from_le_bytes(field(&header, offset)?) as usize) };
        let version = le(8)?;
        let page = le(12)?;
        let hlen = le(2096)?;
        ensure!(
            matches!((version, hlen), (3, 2112) | (4, 2128)),
            "不支持的 vendor_boot 头"
        );
        ensure!(
            page.is_power_of_two() && (2048..=65536).contains(&page),
            "无效的镜像页大小"
        );
        let offset = hlen.next_multiple_of(page) + le(24)?.next_multiple_of(page);
        (format!("vendor_boot_v{version}"), offset, le(2100)?)
    } else if header.starts_with(&TABLE) {
        ("dt_table".into(), 0, be(&header, 4)?)
    } else {
        ("dtb".into(), 0, len)
    };
    ensure!(
        (40..=MAX_TOTAL).contains(&size) && start + size <= len,
        "设备树段超出镜像范围或超过 128 MiB"
    );
    let mut data = vec![0; size];
    file.seek(SeekFrom::Start(start as u64))?;
    file.read_exact(&mut data)?;
    Ok((kind, data))
}

fn checked<T>(result: Result<T, FdtError>) -> Result<T> {
    result.map_err(|e| anyhow::anyhow!("设备树解析失败，{}", e.as_str()))
}

fn item(data: &[u8]) -> Result<Value> {
    let fdt = checked(Fdt::parse(data))?;
    let board = checked(fdt.board_info())?;
    let mut info = json!({
        "board": match board.board {
            Board::Chenfeng => "xiaomi,chenfeng",
            Board::Cliffs => "qcom,cliffs",
            Board::Virt => "qemu,virt",
            Board::Unknown => "unknown",
        },
        "overlay":board.overlay, "bytes":fdt.range().len(),
    });
    if board.overlay {
        info["requires_base_tree"] = json!(true);
        return Ok(info);
    }
    let memory = checked(fdt.physical_memory())?;
    info["memory"] = json!({
        "banks": memory.banks.iter().map(|r| json!({"start":format!("{:#x}",r.start), "bytes":r.size})).collect::<Vec<_>>(),
        "firmware_map_missing":memory.banks.is_empty(),
        "static_regions":memory.fixed.len(),
        "dynamic_regions":memory.pools,
        "dynamic_bytes":memory.pool_bytes,
    });
    match fdt.primary_gic() {
        Ok(gic) => {
            info["gic"] = json!({"version":gic.version.name(), "distributor":format!("{:#x}",gic.distributor),
                "local":format!("{:#x}",gic.local),"local_bytes":gic.local_bytes,"stride":gic.stride,
                "matches_board": board.board.accepts_gic(gic)});
        }
        Err(e) => info["gic_error"] = json!(e.as_str()),
    }
    if let Ok(psci) = fdt.board_psci() {
        info["psci"] = json!(psci.method.as_str());
    }
    if board.board == Board::Virt {
        let cfg = checked(fdt.fw_cfg_mmio_region())?;
        let devices = checked(fdt.virtio_mmio_regions())?;
        checked(virt_transports(cfg, &devices))?;
        info["virt"] = json!({"uart":board.uart,"rtc":board.rtc,"fw_cfg":cfg.is_some(),"virtio":devices.len()});
    }
    Ok(info)
}

fn inspect_table(data: &[u8]) -> Result<Vec<Value>> {
    let total = be(data, 4)?;
    let header = be(data, 8)?;
    let stride = be(data, 12)?;
    let count = be(data, 16)?;
    let offset = be(data, 20)?;
    let version = be(data, 28)?;
    ensure!(
        total <= data.len()
            && header >= 32
            && offset >= header
            && version <= 1
            && (32..=4096).contains(&stride)
            && (1..=MAX_COUNT).contains(&count)
            && offset + count * stride <= total,
        "DT 表头或条目数量无效"
    );
    let mut result = Vec::with_capacity(count);
    let mut sum = 0;
    for index in 0..count {
        let row = offset + index * stride;
        let bytes = be(data, row)?;
        let start = be(data, row + 4)?;
        sum += bytes;
        ensure!(
            (40..=MAX_FDT_SIZE).contains(&bytes)
                && sum <= MAX_TOTAL
                && start >= offset + count * stride
                && start + bytes <= total,
            "DT 条目 {index} 超出范围"
        );
        if version == 1 && be(data, row + 16)? & 0xf != 0 {
            bail!("DT 条目 {index} 使用暂不支持的压缩格式");
        }
        let mut tree =
            item(&data[start..start + bytes]).with_context(|| format!("DT 条目 {index}"))?;
        tree["entry"] = json!(index);
        result.push(tree);
    }
    Ok(result)
}

pub fn inspect(path: &Path) -> Result<()> {
    ensure!(path.is_file(), "请选择本地固件文件");
    let mut file = File::open(path)?;
    let len = usize::try_from(file.metadata()?.len())?;
    let (kind, data) = trees(&mut file, len)?;
    let entries = if data.starts_with(&TABLE) {
        inspect_table(&data)?
    } else {
        let mut items = Vec::new();
        let mut rest = &data[..];
        while !rest.is_empty() {
            ensure!(items.len() < MAX_COUNT, "设备树数量过多");
            let size = checked(Fdt::declared_size(rest))?;
            let tree = rest.get(..size).context("设备树段被截断")?;
            items.push(item(tree)?);
            rest = &rest[size..];
            let padding = rest.iter().take_while(|&&b| b == 0).count();
            rest = &rest[padding..];
        }
        items
    };
    println!(
        "{}",
        serde_json::to_string_pretty(&json!({"format":kind,"trees":entries}))?
    );
    Ok(())
}
