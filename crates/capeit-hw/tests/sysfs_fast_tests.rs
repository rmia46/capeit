use capeit_hw::FastSysfsReader;
use std::fs;
use std::io::Write;
use tempfile::tempdir;

#[test]
fn test_fast_sysfs_reader_reusable_fd() {
    let dir = tempdir().unwrap();
    let file_path = dir.path().join("energy_uj");

    fs::write(&file_path, "1000000\n").unwrap();

    let mut reader = FastSysfsReader::new(&file_path);
    assert_eq!(reader.path(), &file_path);

    let val = reader.read_u64().unwrap();
    assert_eq!(val, 1000000);

    // Update file content while holding open reader
    {
        let mut f = fs::OpenOptions::new()
            .write(true)
            .truncate(true)
            .open(&file_path)
            .unwrap();
        f.write_all(b"1500000\n").unwrap();
    }

    // Reader rewinds and reads updated content without reopening
    let updated = reader.read_u64().unwrap();
    assert_eq!(updated, 1500000);
}

#[test]
fn test_fast_sysfs_reader_types() {
    let dir = tempdir().unwrap();

    let u32_path = dir.path().join("val_u32");
    fs::write(&u32_path, "4800\n").unwrap();
    let mut u32_reader = FastSysfsReader::new(&u32_path);
    assert_eq!(u32_reader.read_u32().unwrap(), 4800);

    let f32_path = dir.path().join("val_f32");
    fs::write(&f32_path, "65.5\n").unwrap();
    let mut f32_reader = FastSysfsReader::new(&f32_path);
    let val_f = f32_reader.read_f32().unwrap();
    assert!((val_f - 65.5).abs() < 0.001);

    let str_path = dir.path().join("val_str");
    fs::write(&str_path, " performance \n").unwrap();
    let mut str_reader = FastSysfsReader::new(&str_path);
    assert_eq!(str_reader.read_string().unwrap(), "performance");
}

#[test]
fn test_fast_sysfs_reader_oneshot_helpers() {
    let dir = tempdir().unwrap();
    let file_path = dir.path().join("metric");
    fs::write(&file_path, "  42000  \n").unwrap();

    let mut buf = [0u8; 32];
    let s = FastSysfsReader::read_trimmed_from(&file_path, &mut buf).unwrap();
    assert_eq!(s, "42000");

    let val_u32 = FastSysfsReader::read_u32_from(&file_path).unwrap();
    assert_eq!(val_u32, 42000);

    let val_u64 = FastSysfsReader::read_u64_from(&file_path).unwrap();
    assert_eq!(val_u64, 42000);
}
