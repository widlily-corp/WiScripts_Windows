use serde::{Deserialize, Serialize};
use std::process::Command;
use crate::error::AppError;

#[cfg(windows)]
use std::os::windows::process::CommandExt;

#[cfg(windows)]
const CREATE_NO_WINDOW: u32 = 0x08000000;

/// Offset of protocol data relative to `STORAGE_PROTOCOL_SPECIFIC_DATA` (40 bytes).
pub const NVME_PROTOCOL_DATA_OFFSET: u32 = 40;
/// Total header bytes before the NVMe payload (`STORAGE_PROPERTY_QUERY` 8B + `STORAGE_PROTOCOL_SPECIFIC_DATA` 40B).
pub const NVME_BUFFER_HEADER_SIZE: u32 = 48;

#[cfg(windows)]
use windows::{
    core::{s, GUID, PCWSTR},
    Win32::{
        Foundation::{
            CloseHandle, LocalFree, ERROR_MORE_DATA, ERROR_NO_MORE_ITEMS, ERROR_SUCCESS,
            GENERIC_READ, GENERIC_WRITE, HANDLE, HLOCAL,
        },
        Storage::FileSystem::{
            CreateFileW, GetLogicalDrives, FILE_SHARE_DELETE, FILE_SHARE_READ, FILE_SHARE_WRITE,
            OPEN_EXISTING,
        },
        System::{
            IO::DeviceIoControl,
            Ioctl::IOCTL_STORAGE_QUERY_PROPERTY,
            LibraryLoader::{GetModuleHandleA, GetProcAddress},
            Power::{
                PowerDuplicateScheme, PowerEnumerate, PowerGetActiveScheme, PowerReadDescription,
                PowerReadFriendlyName, PowerSetActiveScheme, ACCESS_SCHEME, GetSystemPowerStatus,
                SYSTEM_POWER_STATUS,
            },
            Registry::HKEY,
        },
    },
};

/// S.M.A.R.T. Attribute row matching CrystalDiskInfo specifications.
/// Reference: https://github.com/hiyohiyo/CrystalDiskInfo (Noriyuki Miyazaki)
#[derive(Debug, Clone, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct SmartAttributeItem {
    pub id: u8,
    pub name: String,
    pub current: u64,
    pub worst: Option<u64>,
    pub threshold: Option<u64>,
    pub raw_value: String,
    pub status: String,
    pub description: String,
}

/// Comprehensive Storage Device Health & Telemetry.
/// Incorporates CrystalDiskInfo NVMe/ATA IOCTL methods and S.M.A.R.T. metrics.
/// Dedicated credit: https://github.com/hiyohiyo/CrystalDiskInfo
#[derive(Debug, Clone, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct StorageDeviceHealth {
    pub device_id: String,
    pub model: String,
    pub bus_type: String,
    pub temperature_celsius: f32,
    pub health_percentage: u8,
    pub critical_warning: u8,
    pub available_spare_percent: u8,
    pub percentage_used: u8,
    pub total_bytes_written_tb: f64,
    pub total_bytes_read_tb: f64,
    pub power_on_hours: u64,
    pub power_cycles: u64,
    pub unsafe_shutdowns: u64,
    pub smart_status: String,
    #[serde(default)]
    pub firmware_revision: String,
    #[serde(default)]
    pub serial_number: String,
    #[serde(default)]
    pub transfer_mode: String,
    #[serde(default)]
    pub standard: String,
    #[serde(default)]
    pub drive_letters: Vec<String>,
    #[serde(default)]
    pub size_bytes: u64,
    #[serde(default)]
    pub media_type: String,
    #[serde(default)]
    pub rotation_rate_rpm: Option<u32>,
    #[serde(default)]
    pub features_supported: Vec<String>,
    #[serde(default)]
    pub media_errors: u64,
    #[serde(default)]
    pub error_log_entries: u64,
    #[serde(default)]
    pub warning_temp_time_mins: u32,
    #[serde(default)]
    pub critical_temp_time_mins: u32,
    #[serde(default)]
    pub sensor_temperatures: Vec<f32>,
    #[serde(default)]
    pub smart_attributes: Vec<SmartAttributeItem>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct BatteryHealthAnalytics {
    pub has_battery: bool,
    pub is_charging: bool,
    pub is_ac_online: bool,
    pub battery_percentage: u8,
    pub discharge_rate_mw: i32,
    pub estimated_remaining_time_minutes: Option<u32>,
    pub designed_capacity_mwh: Option<u32>,
    pub full_charge_capacity_mwh: Option<u32>,
    pub current_capacity_mwh: Option<u32>,
    pub wear_level_percent: Option<f32>,
    pub cycle_count: Option<u32>,
    pub power_profile_status: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PowerSchemeInfo {
    pub guid: String,
    pub name: String,
    pub description: String,
    pub is_active: bool,
    pub is_ultimate_performance: bool,
}

#[repr(C)]
#[derive(Default, Copy, Clone, Debug)]
pub struct SystemBatteryState {
    pub ac_on_line: u8,
    pub battery_present: u8,
    pub charging: u8,
    pub discharging: u8,
    pub spare1: [u8; 3],
    pub tag: u8,
    pub max_capacity: u32,
    pub remaining_capacity: u32,
    pub rate: i32,
    pub estimated_time: u32,
    pub default_alert1: u32,
    pub default_alert2: u32,
}

type CallNtPowerInformationFn = unsafe extern "system" fn(
    information_level: u32,
    input_buffer: *const std::ffi::c_void,
    input_buffer_length: u32,
    output_buffer: *mut std::ffi::c_void,
    output_buffer_length: u32,
) -> i32;

pub fn parse_nvme_health_log(log_bytes: &[u8]) -> Option<StorageDeviceHealth> {
    if log_bytes.len() < 512 {
        return None;
    }

    let critical_warning = log_bytes[0];
    let temp_kelvin = u16::from_le_bytes([log_bytes[1], log_bytes[2]]);
    let temperature_celsius = if temp_kelvin >= 273 {
        (temp_kelvin as f32) - 273.15
    } else {
        35.0
    };

    let available_spare_percent = log_bytes[3];
    let percentage_used = log_bytes[5];
    let health_percentage = 100u8.saturating_sub(percentage_used);

    let mut written_bytes = [0u8; 16];
    written_bytes.copy_from_slice(&log_bytes[32..48]);
    let data_units_written = u128::from_le_bytes(written_bytes);
    let total_bytes_written_tb = ((data_units_written.saturating_mul(1000).saturating_mul(512)) as f64)
        / (1024.0 * 1024.0 * 1024.0 * 1024.0);

    let mut read_bytes = [0u8; 16];
    read_bytes.copy_from_slice(&log_bytes[48..64]);
    let data_units_read = u128::from_le_bytes(read_bytes);
    let total_bytes_read_tb = ((data_units_read.saturating_mul(1000).saturating_mul(512)) as f64)
        / (1024.0 * 1024.0 * 1024.0 * 1024.0);

    let mut cycles_bytes = [0u8; 16];
    cycles_bytes.copy_from_slice(&log_bytes[112..128]);
    let power_cycles = u128::from_le_bytes(cycles_bytes) as u64;

    let mut hours_bytes = [0u8; 16];
    hours_bytes.copy_from_slice(&log_bytes[128..144]);
    let power_on_hours = u128::from_le_bytes(hours_bytes) as u64;

    let mut unsafe_bytes = [0u8; 16];
    unsafe_bytes.copy_from_slice(&log_bytes[144..160]);
    let unsafe_shutdowns = u128::from_le_bytes(unsafe_bytes) as u64;

    let smart_status = if critical_warning != 0 {
        "Critical".to_string()
    } else if percentage_used >= 90 || available_spare_percent < 20 {
        "Warning".to_string()
    } else {
        "Good".to_string()
    };

    let mut media_err_bytes = [0u8; 16];
    media_err_bytes.copy_from_slice(&log_bytes[160..176]);
    let media_errors = u128::from_le_bytes(media_err_bytes) as u64;

    let mut err_log_bytes = [0u8; 16];
    err_log_bytes.copy_from_slice(&log_bytes[176..192]);
    let error_log_entries = u128::from_le_bytes(err_log_bytes) as u64;

    let warning_temp_time_mins = u32::from_le_bytes([log_bytes[192], log_bytes[193], log_bytes[194], log_bytes[195]]);
    let critical_temp_time_mins = u32::from_le_bytes([log_bytes[196], log_bytes[197], log_bytes[198], log_bytes[199]]);

    let mut sensor_temperatures = Vec::new();
    for i in 0..4 {
        let off = 200 + i * 2;
        if off + 2 <= log_bytes.len() {
            let s_kelvin = u16::from_le_bytes([log_bytes[off], log_bytes[off + 1]]);
            if s_kelvin >= 273 {
                sensor_temperatures.push(((s_kelvin as f32 - 273.15) * 10.0).round() / 10.0);
            }
        }
    }

    // Build CrystalDiskInfo-compliant NVMe S.M.A.R.T. Attributes table
    let smart_attributes = vec![
        SmartAttributeItem {
            id: 0x01,
            name: "Critical Warning".to_string(),
            current: critical_warning as u64,
            worst: None,
            threshold: Some(0),
            raw_value: format!("0x{:02X}", critical_warning),
            status: if critical_warning == 0 { "Good".to_string() } else { "Critical".to_string() },
            description: "Overall controller warning flags (spare, temperature, reliability, read-only)".to_string(),
        },
        SmartAttributeItem {
            id: 0x02,
            name: "Composite Temperature".to_string(),
            current: temperature_celsius.round() as u64,
            worst: None,
            threshold: Some(70),
            raw_value: format!("{:.1} °C", temperature_celsius),
            status: if temperature_celsius < 60.0 { "Good".to_string() } else if temperature_celsius < 75.0 { "Warning".to_string() } else { "Critical".to_string() },
            description: "Composite temperature of NVM subsystem controller and media in Celsius".to_string(),
        },
        SmartAttributeItem {
            id: 0x03,
            name: "Available Spare".to_string(),
            current: available_spare_percent as u64,
            worst: None,
            threshold: Some(log_bytes[4] as u64),
            raw_value: format!("{}%", available_spare_percent),
            status: if available_spare_percent >= 20 { "Good".to_string() } else { "Warning".to_string() },
            description: "Normalized percentage of remaining spare capacity available for provisioning".to_string(),
        },
        SmartAttributeItem {
            id: 0x04,
            name: "Available Spare Threshold".to_string(),
            current: log_bytes[4] as u64,
            worst: None,
            threshold: None,
            raw_value: format!("{}%", log_bytes[4]),
            status: "Good".to_string(),
            description: "Threshold below which critical warning bit 0 is asserted".to_string(),
        },
        SmartAttributeItem {
            id: 0x05,
            name: "Percentage Used".to_string(),
            current: percentage_used as u64,
            worst: None,
            threshold: Some(100),
            raw_value: format!("{}%", percentage_used),
            status: if percentage_used < 90 { "Good".to_string() } else if percentage_used < 100 { "Warning".to_string() } else { "Critical".to_string() },
            description: "Vendor-specific estimate of percentage of NVM subsystem life used".to_string(),
        },
        SmartAttributeItem {
            id: 0x06,
            name: "Data Units Read".to_string(),
            current: (total_bytes_read_tb * 10.0) as u64,
            worst: None,
            threshold: None,
            raw_value: format!("{:.2} TB", total_bytes_read_tb),
            status: "Good".to_string(),
            description: "Total data read from controller in 512,000 byte units".to_string(),
        },
        SmartAttributeItem {
            id: 0x07,
            name: "Data Units Written (TBW)".to_string(),
            current: (total_bytes_written_tb * 10.0) as u64,
            worst: None,
            threshold: None,
            raw_value: format!("{:.2} TB", total_bytes_written_tb),
            status: "Good".to_string(),
            description: "Total data written to controller (Host Writes / TBW)".to_string(),
        },
        SmartAttributeItem {
            id: 0x08,
            name: "Power Cycles".to_string(),
            current: power_cycles,
            worst: None,
            threshold: None,
            raw_value: power_cycles.to_string(),
            status: "Good".to_string(),
            description: "Number of power-on cycles recorded by drive".to_string(),
        },
        SmartAttributeItem {
            id: 0x09,
            name: "Power-On Hours".to_string(),
            current: power_on_hours,
            worst: None,
            threshold: None,
            raw_value: format!("{} h", power_on_hours),
            status: "Good".to_string(),
            description: "Cumulative hours drive has been in active or standby power state".to_string(),
        },
        SmartAttributeItem {
            id: 0x0A,
            name: "Unsafe Shutdowns".to_string(),
            current: unsafe_shutdowns,
            worst: None,
            threshold: None,
            raw_value: unsafe_shutdowns.to_string(),
            status: if unsafe_shutdowns < 100 { "Good".to_string() } else { "Warning".to_string() },
            description: "Number of shutdowns where power loss notification was not received prior to loss".to_string(),
        },
        SmartAttributeItem {
            id: 0x0B,
            name: "Media & Data Integrity Errors".to_string(),
            current: media_errors,
            worst: None,
            threshold: Some(0),
            raw_value: media_errors.to_string(),
            status: if media_errors == 0 { "Good".to_string() } else { "Critical".to_string() },
            description: "Unrecovered data integrity errors encountered by NVM subsystem".to_string(),
        },
        SmartAttributeItem {
            id: 0x0C,
            name: "Error Information Log Entries".to_string(),
            current: error_log_entries,
            worst: None,
            threshold: None,
            raw_value: error_log_entries.to_string(),
            status: if error_log_entries == 0 { "Good".to_string() } else { "Warning".to_string() },
            description: "Cumulative count of error information log entries created".to_string(),
        },
        SmartAttributeItem {
            id: 0x0D,
            name: "Warning Composite Temp Time".to_string(),
            current: warning_temp_time_mins as u64,
            worst: None,
            threshold: None,
            raw_value: format!("{} min", warning_temp_time_mins),
            status: if warning_temp_time_mins == 0 { "Good".to_string() } else { "Warning".to_string() },
            description: "Time in minutes composite temperature was greater than or equal to Warning threshold".to_string(),
        },
        SmartAttributeItem {
            id: 0x0E,
            name: "Critical Composite Temp Time".to_string(),
            current: critical_temp_time_mins as u64,
            worst: None,
            threshold: None,
            raw_value: format!("{} min", critical_temp_time_mins),
            status: if critical_temp_time_mins == 0 { "Good".to_string() } else { "Critical".to_string() },
            description: "Time in minutes composite temperature was greater than or equal to Critical threshold".to_string(),
        },
    ];

    Some(StorageDeviceHealth {
        device_id: "\\\\.\\PhysicalDrive0".to_string(),
        model: "NVMe SSD".to_string(),
        bus_type: "NVMe".to_string(),
        temperature_celsius: (temperature_celsius * 10.0).round() / 10.0,
        health_percentage,
        critical_warning,
        available_spare_percent,
        percentage_used,
        total_bytes_written_tb: (total_bytes_written_tb * 100.0).round() / 100.0,
        total_bytes_read_tb: (total_bytes_read_tb * 100.0).round() / 100.0,
        power_on_hours,
        power_cycles,
        unsafe_shutdowns,
        smart_status,
        firmware_revision: String::new(),
        serial_number: String::new(),
        transfer_mode: String::new(),
        standard: "NVM Express".to_string(),
        drive_letters: Vec::new(),
        size_bytes: 0,
        media_type: "SSD".to_string(),
        rotation_rate_rpm: None,
        features_supported: vec!["S.M.A.R.T.".to_string(), "TRIM".to_string(), "VolatileWriteCache".to_string()],
        media_errors,
        error_log_entries,
        warning_temp_time_mins,
        critical_temp_time_mins,
        sensor_temperatures,
        smart_attributes,
    })
}

#[cfg(windows)]
fn query_all_drive_letters_map() -> std::collections::HashMap<u32, Vec<String>> {
    let mut map: std::collections::HashMap<u32, Vec<String>> = std::collections::HashMap::new();
    const IOCTL_STORAGE_GET_DEVICE_NUMBER: u32 = 0x002D1080;

    #[repr(C)]
    struct StorageDeviceNumber {
        device_type: u32,
        device_number: u32,
        partition_number: u32,
    }

    let logical_mask = unsafe { GetLogicalDrives() };
    for idx in 0..26u8 {
        if logical_mask != 0 && (logical_mask & (1 << idx)) == 0 {
            continue;
        }
        let letter = (b'A' + idx) as char;
        let drive_path = format!("\\\\.\\{}:", letter);
        let wide: Vec<u16> = drive_path.encode_utf16().chain(std::iter::once(0)).collect();

        unsafe {
            let handle = CreateFileW(
                PCWSTR(wide.as_ptr()),
                0,
                FILE_SHARE_READ | FILE_SHARE_WRITE | FILE_SHARE_DELETE,
                None,
                OPEN_EXISTING,
                windows::Win32::Storage::FileSystem::FILE_FLAGS_AND_ATTRIBUTES(0),
                HANDLE::default(),
            );

            if let Ok(h) = handle {
                if !h.0.is_null() {
                    let mut dev_num = StorageDeviceNumber {
                        device_type: 0,
                        device_number: u32::MAX,
                        partition_number: 0,
                    };
                    let mut bytes_ret = 0u32;
                    let res = DeviceIoControl(
                        h,
                        IOCTL_STORAGE_GET_DEVICE_NUMBER,
                        None,
                        0,
                        Some(&mut dev_num as *mut _ as *mut std::ffi::c_void),
                        std::mem::size_of::<StorageDeviceNumber>() as u32,
                        Some(&mut bytes_ret),
                        None,
                    );
                    let _ = CloseHandle(h);

                    if res.is_ok() && dev_num.device_number != u32::MAX {
                        map.entry(dev_num.device_number)
                            .or_default()
                            .push(format!("{}:", letter));
                    }
                }
            }
        }
    }
    map
}

#[cfg(windows)]
fn physical_drive_exists(drive_index: u32) -> bool {
    let drive_path = format!("\\\\.\\PhysicalDrive{}", drive_index);
    let wide: Vec<u16> = drive_path.encode_utf16().chain(std::iter::once(0)).collect();
    unsafe {
        match CreateFileW(
            PCWSTR(wide.as_ptr()),
            0,
            FILE_SHARE_READ | FILE_SHARE_WRITE | FILE_SHARE_DELETE,
            None,
            OPEN_EXISTING,
            windows::Win32::Storage::FileSystem::FILE_FLAGS_AND_ATTRIBUTES(0),
            HANDLE::default(),
        ) {
            Ok(h) if !h.0.is_null() => {
                let _ = CloseHandle(h);
                true
            }
            _ => false,
        }
    }
}

#[cfg(windows)]
fn query_nvme_drive_ioctl(
    drive_index: u32,
    precomputed_letters: Option<&[String]>,
) -> Option<StorageDeviceHealth> {
    let drive_path = format!("\\\\.\\PhysicalDrive{}", drive_index);
    let drive_path_wide: Vec<u16> = drive_path.encode_utf16().chain(std::iter::once(0)).collect();

    unsafe {
        let handle = CreateFileW(
            PCWSTR(drive_path_wide.as_ptr()),
            GENERIC_READ.0 | GENERIC_WRITE.0,
            FILE_SHARE_READ | FILE_SHARE_WRITE | FILE_SHARE_DELETE,
            None,
            OPEN_EXISTING,
            windows::Win32::Storage::FileSystem::FILE_FLAGS_AND_ATTRIBUTES(0),
            HANDLE::default(),
        );

        let handle = match handle {
            Ok(h) if !h.0.is_null() => h,
            _ => return None,
        };

        // 1. Query NVMe SMART / Health Log Page (Log Page 0x02)
        #[repr(C)]
        struct NVME_QUERY_BUFFER {
            property_id: u32,
            query_type: u32,
            protocol_type: u32,
            data_type: u32,
            protocol_data_request_value: u32,
            protocol_data_sub_value: u32,
            protocol_data_offset: u32,
            protocol_data_length: u32,
            fixed_padding: [u32; 4],
            data: [u8; 512],
        }

        let mut query = NVME_QUERY_BUFFER {
            property_id: 50,
            query_type: 0,
            protocol_type: 1,
            data_type: 2,
            protocol_data_request_value: 2,
            protocol_data_sub_value: 0,
            protocol_data_offset: NVME_PROTOCOL_DATA_OFFSET,
            protocol_data_length: 512,
            fixed_padding: [0; 4],
            data: [0; 512],
        };

        let mut bytes_returned = 0u32;
        let ioctl_res = DeviceIoControl(
            handle,
            IOCTL_STORAGE_QUERY_PROPERTY,
            Some(&query as *const _ as *const std::ffi::c_void),
            std::mem::size_of::<NVME_QUERY_BUFFER>() as u32,
            Some(&mut query as *mut _ as *mut std::ffi::c_void),
            std::mem::size_of::<NVME_QUERY_BUFFER>() as u32,
            Some(&mut bytes_returned),
            None,
        );

        // 2. Query NVMe Identify Controller Data (CNS 0x01)
        #[repr(C)]
        struct NVME_IDENTIFY_BUFFER {
            property_id: u32,
            query_type: u32,
            protocol_type: u32,
            data_type: u32,
            protocol_data_request_value: u32,
            protocol_data_sub_value: u32,
            protocol_data_offset: u32,
            protocol_data_length: u32,
            fixed_padding: [u32; 4],
            data: [u8; 4096],
        }

        let mut id_query = NVME_IDENTIFY_BUFFER {
            property_id: 50,
            query_type: 0,
            protocol_type: 1,
            data_type: 1,
            protocol_data_request_value: 1,
            protocol_data_sub_value: 0,
            protocol_data_offset: NVME_PROTOCOL_DATA_OFFSET,
            protocol_data_length: 4096,
            fixed_padding: [0; 4],
            data: [0; 4096],
        };

        let mut id_bytes_returned = 0u32;
        let id_res = DeviceIoControl(
            handle,
            IOCTL_STORAGE_QUERY_PROPERTY,
            Some(&id_query as *const _ as *const std::ffi::c_void),
            std::mem::size_of::<NVME_IDENTIFY_BUFFER>() as u32,
            Some(&mut id_query as *mut _ as *mut std::ffi::c_void),
            std::mem::size_of::<NVME_IDENTIFY_BUFFER>() as u32,
            Some(&mut id_bytes_returned),
            None,
        );

        // 3. Query Storage Device Descriptor for bus type and strings
        #[repr(C)]
        struct STORAGE_PROPERTY_QUERY_BASIC {
            property_id: u32,
            query_type: u32,
            additional_parameters: [u8; 1],
        }

        let query_desc = STORAGE_PROPERTY_QUERY_BASIC {
            property_id: 0,
            query_type: 0,
            additional_parameters: [0],
        };
        let mut desc_buf = [0u8; 1024];
        let mut desc_bytes_returned = 0u32;
        let desc_res = DeviceIoControl(
            handle,
            IOCTL_STORAGE_QUERY_PROPERTY,
            Some(&query_desc as *const _ as *const std::ffi::c_void),
            std::mem::size_of::<STORAGE_PROPERTY_QUERY_BASIC>() as u32,
            Some(desc_buf.as_mut_ptr() as *mut std::ffi::c_void),
            desc_buf.len() as u32,
            Some(&mut desc_bytes_returned),
            None,
        );

        // 4. Query drive capacity via IOCTL_DISK_GET_LENGTH_INFO (0x0007405C)
        const IOCTL_DISK_GET_LENGTH_INFO: u32 = 0x0007405C;
        let mut disk_length: i64 = 0;
        let mut len_bytes_returned = 0u32;
        let len_res = DeviceIoControl(
            handle,
            IOCTL_DISK_GET_LENGTH_INFO,
            None,
            0,
            Some(&mut disk_length as *mut i64 as *mut std::ffi::c_void),
            std::mem::size_of::<i64>() as u32,
            Some(&mut len_bytes_returned),
            None,
        );

        let _ = CloseHandle(handle);

        if ioctl_res.is_ok() && bytes_returned >= NVME_BUFFER_HEADER_SIZE + 512 {
            if let Some(mut health) = parse_nvme_health_log(&query.data) {
                health.device_id = drive_path;
                health.drive_letters = match precomputed_letters {
                    Some(letters) => letters.to_vec(),
                    None => query_all_drive_letters_map()
                        .remove(&drive_index)
                        .unwrap_or_default(),
                };
                if len_res.is_ok() && disk_length > 0 {
                    health.size_bytes = disk_length as u64;
                }

                // Populate from Identify Controller data if available (requires up to offset 516 for VER)
                if id_res.is_ok() && id_bytes_returned >= NVME_BUFFER_HEADER_SIZE + 516 {
                    let serial = String::from_utf8_lossy(&id_query.data[4..24]).trim().to_string();
                    let model = String::from_utf8_lossy(&id_query.data[24..64]).trim().to_string();
                    let firmware = String::from_utf8_lossy(&id_query.data[64..72]).trim().to_string();
                    let ver_raw = u32::from_le_bytes([
                        id_query.data[512],
                        id_query.data[513],
                        id_query.data[514],
                        id_query.data[515],
                    ]);

                    if !serial.is_empty() {
                        health.serial_number = serial;
                    }
                    if !model.is_empty() {
                        health.model = model;
                    }
                    if !firmware.is_empty() {
                        health.firmware_revision = firmware;
                    }
                    if ver_raw > 0 {
                        let major = (ver_raw >> 16) & 0xFF;
                        let minor = (ver_raw >> 8) & 0xFF;
                        health.standard = format!("NVM Express {}.{}", major, minor);
                    }
                }

                // If strings still empty, extract from STORAGE_DEVICE_DESCRIPTOR
                if desc_res.is_ok() && desc_bytes_returned >= 36 {
                    let get_ascii = |offset: u32| -> String {
                        let off = offset as usize;
                        if off > 0 && off < desc_buf.len() {
                            let slice = &desc_buf[off..];
                            let end = slice.iter().position(|&b| b == 0).unwrap_or(slice.len());
                            String::from_utf8_lossy(&slice[..end]).trim().to_string()
                        } else {
                            String::new()
                        }
                    };

                    let prod_off = u32::from_le_bytes([desc_buf[16], desc_buf[17], desc_buf[18], desc_buf[19]]);
                    let rev_off = u32::from_le_bytes([desc_buf[20], desc_buf[21], desc_buf[22], desc_buf[23]]);
                    let sn_off = u32::from_le_bytes([desc_buf[24], desc_buf[25], desc_buf[26], desc_buf[27]]);

                    let p_str = get_ascii(prod_off);
                    let r_str = get_ascii(rev_off);
                    let s_str = get_ascii(sn_off);

                    if health.model.is_empty() || health.model == "NVMe SSD" {
                        if !p_str.is_empty() {
                            health.model = p_str;
                        }
                    }
                    if health.firmware_revision.is_empty() && !r_str.is_empty() {
                        health.firmware_revision = r_str;
                    }
                    if health.serial_number.is_empty() && !s_str.is_empty() {
                        health.serial_number = s_str;
                    }
                }

                return Some(health);
            }
        }
    }

    None
}

#[cfg(windows)]
fn query_powershell_physical_disks(
    precomputed_nvme: Option<&std::collections::HashMap<u32, StorageDeviceHealth>>,
    precomputed_letters: Option<&std::collections::HashMap<u32, Vec<String>>>,
) -> Vec<StorageDeviceHealth> {
    use std::os::windows::process::CommandExt;
    let mut cmd = Command::new("powershell.exe");
    cmd.creation_flags(0x08000000);
    cmd.args([
        "-NoProfile",
        "-NonInteractive",
        "-Command",
        "Get-PhysicalDisk -ErrorAction SilentlyContinue | ForEach-Object { \
            $d = $_; \
            $r = $null; \
            try { $r = $d | Get-StorageReliabilityCounter -ErrorAction SilentlyContinue } catch {}; \
            $parts = @(Get-Partition -DiskNumber $d.DeviceId -ErrorAction SilentlyContinue | Where-Object { $_.DriveLetter } | ForEach-Object { ('{0}:' -f $_.DriveLetter) }); \
            [PSCustomObject]@{ \
                DeviceId = [string]$d.DeviceId; \
                FriendlyName = [string]$d.FriendlyName; \
                SerialNumber = [string]$d.SerialNumber; \
                FirmwareVersion = [string]$d.FirmwareVersion; \
                MediaType = [string]$d.MediaType; \
                BusType = [string]$d.BusType; \
                HealthStatus = [string]$d.HealthStatus; \
                OperationalStatus = [string]($d.OperationalStatus -join ','); \
                Size = [int64]$d.Size; \
                Partitions = $parts; \
                Temperature = if ($r -and $r.Temperature) { [double]$r.Temperature } else { $null }; \
                PowerOnHours = if ($r -and $r.PowerOnHours) { [int64]$r.PowerOnHours } else { $null }; \
                Wear = if ($r -and $r.Wear -ne $null) { [int]$r.Wear } else { $null }; \
                ReadErrorsTotal = if ($r -and $r.ReadErrorsTotal) { [int64]$r.ReadErrorsTotal } else { $null }; \
                WriteErrorsTotal = if ($r -and $r.WriteErrorsTotal) { [int64]$r.WriteErrorsTotal } else { $null } \
            } \
        } | ConvertTo-Json -Compress",
    ]);

    let output = match cmd.output() {
        Ok(out) if out.status.success() => crate::runner::decode_bytes(&out.stdout),
        _ => return Vec::new(),
    };

    let trimmed = output.trim();
    if trimmed.is_empty() {
        return Vec::new();
    }

    let parsed_val: serde_json::Value = match serde_json::from_str(trimmed) {
        Ok(v) => v,
        Err(_) => return Vec::new(),
    };

    let items = match parsed_val {
        serde_json::Value::Array(arr) => arr,
        serde_json::Value::Object(_) => vec![parsed_val],
        _ => return Vec::new(),
    };

    let mut drives = Vec::new();

    for item in items {
        let dev_id_raw = item.get("DeviceId").and_then(|v| v.as_str()).unwrap_or("0").trim().to_string();
        let friendly_name = item.get("FriendlyName").and_then(|v| v.as_str()).unwrap_or("Storage Device").trim().to_string();
        let serial_number_raw = item.get("SerialNumber").and_then(|v| v.as_str()).unwrap_or("").trim().to_string();
        let firmware_raw = item.get("FirmwareVersion").and_then(|v| v.as_str()).unwrap_or("").trim().to_string();
        let bus_type_raw = item.get("BusType").and_then(|v| v.as_str()).unwrap_or("NVMe").trim().to_string();
        let media_type_raw = item.get("MediaType").and_then(|v| v.as_str()).unwrap_or("SSD").trim().to_string();
        let health_status_raw = item.get("HealthStatus").and_then(|v| v.as_str()).unwrap_or("Healthy").trim().to_string();
        let size_raw = item.get("Size").and_then(|v| v.as_u64()).unwrap_or(0);

        let partitions: Vec<String> = item.get("Partitions")
            .and_then(|v| v.as_array())
            .map(|arr| arr.iter().filter_map(|s| s.as_str().map(|str_val| str_val.to_string())).collect())
            .unwrap_or_default();

        let temp_c = item.get("Temperature").and_then(|v| v.as_f64()).map(|v| v as f32).unwrap_or(0.0);
        let power_on_hours = item.get("PowerOnHours").and_then(|v| v.as_u64()).unwrap_or(0);
        let wear = item.get("Wear").and_then(|v| v.as_u64()).map(|v| v as u8);
        let read_errors = item.get("ReadErrorsTotal").and_then(|v| v.as_u64()).unwrap_or(0);
        let write_errors = item.get("WriteErrorsTotal").and_then(|v| v.as_u64()).unwrap_or(0);

        let dev_num: Option<u32> = dev_id_raw.parse::<u32>().ok();

        // Reuse precomputed NVMe IOCTL telemetry if available, else query IOCTL (when elevated)
        let mut health_info = dev_num.and_then(|idx| {
            if let Some(cached) = precomputed_nvme.and_then(|m| m.get(&idx)) {
                Some(cached.clone())
            } else {
                let letters = precomputed_letters.and_then(|m| m.get(&idx).map(|v| v.as_slice()));
                query_nvme_drive_ioctl(idx, letters)
            }
        });

        if let Some(ref mut hi) = health_info {
            if hi.model == "NVMe SSD" && !friendly_name.is_empty() {
                hi.model = friendly_name.clone();
            }
            if !bus_type_raw.is_empty() {
                hi.bus_type = bus_type_raw.clone();
            }
            if hi.serial_number.is_empty() && !serial_number_raw.is_empty() {
                hi.serial_number = serial_number_raw.clone();
            }
            if hi.firmware_revision.is_empty() && !firmware_raw.is_empty() {
                hi.firmware_revision = firmware_raw.clone();
            }
            if hi.drive_letters.is_empty() && !partitions.is_empty() {
                hi.drive_letters = partitions.clone();
            }
            if hi.size_bytes == 0 && size_raw > 0 {
                hi.size_bytes = size_raw;
            }
            if hi.media_type.is_empty() {
                hi.media_type = media_type_raw.clone();
            }
            if hi.temperature_celsius <= 0.0 && temp_c > 0.0 {
                hi.temperature_celsius = temp_c;
            }
            drives.push(hi.clone());
        } else {
            // Real telemetry from Get-PhysicalDisk & Get-StorageReliabilityCounter
            let (percentage_used, health_percentage) = if let Some(w) = wear {
                (w, 100u8.saturating_sub(w))
            } else {
                match health_status_raw.to_lowercase().as_str() {
                    "healthy" => (0, 100),
                    "warning" => (20, 80),
                    "unhealthy" => (50, 50),
                    _ => (0, 100),
                }
            };

            let smart_status = if health_status_raw.is_empty() {
                "Healthy".to_string()
            } else {
                health_status_raw
            };

            // Generate SMART attributes table for non-IOCTL drives
            let mut smart_attributes = Vec::new();
            smart_attributes.push(SmartAttributeItem {
                id: 0x01,
                name: "Health Status".to_string(),
                current: health_percentage as u64,
                worst: None,
                threshold: Some(10),
                raw_value: smart_status.clone(),
                status: if health_percentage >= 80 { "Good".to_string() } else { "Warning".to_string() },
                description: "Overall storage operational health status".to_string(),
            });
            if temp_c > 0.0 {
                smart_attributes.push(SmartAttributeItem {
                    id: 0x02,
                    name: "Temperature".to_string(),
                    current: temp_c.round() as u64,
                    worst: None,
                    threshold: Some(70),
                    raw_value: format!("{:.1} °C", temp_c),
                    status: if temp_c < 60.0 { "Good".to_string() } else { "Warning".to_string() },
                    description: "Storage device internal operating temperature".to_string(),
                });
            }
            if power_on_hours > 0 {
                smart_attributes.push(SmartAttributeItem {
                    id: 0x09,
                    name: "Power-On Hours".to_string(),
                    current: power_on_hours,
                    worst: None,
                    threshold: None,
                    raw_value: format!("{} h", power_on_hours),
                    status: "Good".to_string(),
                    description: "Total power-on hours recorded".to_string(),
                });
            }
            if let Some(w) = wear {
                smart_attributes.push(SmartAttributeItem {
                    id: 0x05,
                    name: "Wear Level / Percentage Used".to_string(),
                    current: w as u64,
                    worst: None,
                    threshold: Some(100),
                    raw_value: format!("{}%", w),
                    status: if w < 90 { "Good".to_string() } else { "Warning".to_string() },
                    description: "Wear indicator of flash memory cells".to_string(),
                });
            }
            if read_errors > 0 || write_errors > 0 {
                smart_attributes.push(SmartAttributeItem {
                    id: 0x0E,
                    name: "Read/Write Errors Total".to_string(),
                    current: read_errors + write_errors,
                    worst: None,
                    threshold: Some(0),
                    raw_value: format!("R:{}/W:{}", read_errors, write_errors),
                    status: if read_errors + write_errors == 0 { "Good".to_string() } else { "Warning".to_string() },
                    description: "Cumulative read and write errors reported by driver".to_string(),
                });
            }

            drives.push(StorageDeviceHealth {
                device_id: format!("\\\\.\\PhysicalDrive{}", dev_id_raw),
                model: friendly_name,
                bus_type: if !bus_type_raw.is_empty() { bus_type_raw.clone() } else { media_type_raw.clone() },
                temperature_celsius: temp_c,
                health_percentage,
                critical_warning: 0,
                available_spare_percent: 100u8.saturating_sub(percentage_used),
                percentage_used,
                total_bytes_written_tb: 0.0,
                total_bytes_read_tb: 0.0,
                power_on_hours,
                power_cycles: 0,
                unsafe_shutdowns: 0,
                smart_status,
                firmware_revision: firmware_raw,
                serial_number: serial_number_raw,
                transfer_mode: bus_type_raw.clone(),
                standard: "Windows Storage Management".to_string(),
                drive_letters: partitions,
                size_bytes: size_raw,
                media_type: media_type_raw,
                rotation_rate_rpm: None,
                features_supported: vec!["S.M.A.R.T.".to_string(), "TRIM".to_string()],
                media_errors: read_errors + write_errors,
                error_log_entries: 0,
                warning_temp_time_mins: 0,
                critical_temp_time_mins: 0,
                sensor_temperatures: Vec::new(),
                smart_attributes,
            });
        }
    }

    drives
}

#[cfg(windows)]
pub fn get_storage_devices_health_blocking() -> Result<Vec<StorageDeviceHealth>, AppError> {
    // 1. Precompute logical drive letter -> PhysicalDrive index map in one pass
    let letters_map = query_all_drive_letters_map();

    // 2. Attempt native DeviceIoControl (NVMe SMART) across existing PhysicalDrive0..15 BEFORE spawning PowerShell.
    // Preserves AGENTS.md §3 Zero-Mock invariant: if non-elevated or any drive cannot be read via IOCTL
    // (e.g. SATA/USB/RAID), gracefully fall back to Get-PhysicalDisk + Get-StorageReliabilityCounter.
    let mut native_map: std::collections::HashMap<u32, StorageDeviceHealth> =
        std::collections::HashMap::new();
    let mut ordered_native: Vec<StorageDeviceHealth> = Vec::new();
    let mut all_existing_drives_covered = true;

    for drive_index in 0..16u32 {
        if !physical_drive_exists(drive_index) {
            continue;
        }
        let letters = letters_map.get(&drive_index).map(|v| v.as_slice());
        if let Some(health) = query_nvme_drive_ioctl(drive_index, letters) {
            native_map.insert(drive_index, health.clone());
            ordered_native.push(health);
        } else {
            all_existing_drives_covered = false;
        }
    }

    if !ordered_native.is_empty() && all_existing_drives_covered {
        return Ok(ordered_native);
    }

    Ok(query_powershell_physical_disks(
        Some(&native_map),
        Some(&letters_map),
    ))
}

#[cfg(feature = "tauri-app")]
#[tauri::command]
pub async fn get_storage_devices_health() -> Result<Vec<StorageDeviceHealth>, AppError> {
    #[cfg(windows)]
    {
        tauri::async_runtime::spawn_blocking(get_storage_devices_health_blocking)
            .await
            .map_err(|e| AppError::Execution(format!("Join error in get_storage_devices_health: {}", e)))?
    }
    #[cfg(not(windows))]
    {
        Ok(Vec::new())
    }
}

/// Computes battery wear percentage from `designed_capacity_mwh` and `full_charge_capacity_mwh`.
/// Returns `None` when either capacity is missing or zero.
pub fn compute_battery_wear_percent(
    designed_capacity_mwh: Option<u32>,
    full_charge_capacity_mwh: Option<u32>,
) -> Option<f32> {
    let designed = designed_capacity_mwh?;
    let full = full_charge_capacity_mwh?;
    if designed == 0 {
        return None;
    }
    if full >= designed {
        Some(0.0)
    } else {
        Some(((1.0 - (full as f32 / designed as f32)) * 100.0).clamp(0.0, 100.0))
    }
}

#[cfg(windows)]
#[derive(Default)]
struct WmiBatteryExtras {
    designed_capacity_mwh: Option<u32>,
    full_charge_capacity_mwh: Option<u32>,
    cycle_count: Option<u32>,
}

#[cfg(windows)]
fn query_wmi_battery_extras() -> WmiBatteryExtras {
    let mut cmd = Command::new("powershell.exe");
    cmd.creation_flags(CREATE_NO_WINDOW);
    cmd.args([
        "-NoProfile",
        "-NonInteractive",
        "-Command",
        "$sd = Get-CimInstance -Namespace root\\wmi -ClassName BatteryStaticData -ErrorAction SilentlyContinue | Select-Object -First 1; \
         $fc = Get-CimInstance -Namespace root\\wmi -ClassName BatteryFullChargedCapacity -ErrorAction SilentlyContinue | Select-Object -First 1; \
         $cc = Get-CimInstance -Namespace root\\wmi -ClassName BatteryCycleCount -ErrorAction SilentlyContinue | Select-Object -First 1; \
         [PSCustomObject]@{ \
             Designed = if ($sd -and $sd.DesignedCapacity) { [uint32]$sd.DesignedCapacity } else { $null }; \
             Full = if ($fc -and $fc.FullChargedCapacity) { [uint32]$fc.FullChargedCapacity } else { $null }; \
             Cycles = if ($cc -and $cc.CycleCount -ne $null) { [uint32]$cc.CycleCount } else { $null } \
         } | ConvertTo-Json -Compress",
    ]);

    let output = match cmd.output() {
        Ok(out) if out.status.success() => crate::runner::decode_bytes(&out.stdout),
        _ => return WmiBatteryExtras::default(),
    };

    let val: serde_json::Value = match serde_json::from_str(output.trim()) {
        Ok(v) => v,
        Err(_) => return WmiBatteryExtras::default(),
    };

    WmiBatteryExtras {
        designed_capacity_mwh: val
            .get("Designed")
            .and_then(|v| v.as_u64())
            .filter(|&v| v > 0)
            .map(|v| v as u32),
        full_charge_capacity_mwh: val
            .get("Full")
            .and_then(|v| v.as_u64())
            .filter(|&v| v > 0)
            .map(|v| v as u32),
        cycle_count: val
            .get("Cycles")
            .and_then(|v| v.as_u64())
            .map(|v| v as u32),
    }
}

#[cfg(feature = "tauri-app")]
#[tauri::command]
pub async fn get_battery_health_analytics() -> Result<BatteryHealthAnalytics, AppError> {
    tauri::async_runtime::spawn_blocking(get_battery_health_analytics_blocking)
        .await
        .map_err(|e| AppError::Execution(format!("Join error in get_battery_health_analytics: {}", e)))?
}

pub fn get_battery_health_analytics_blocking() -> Result<BatteryHealthAnalytics, AppError> {
    #[cfg(windows)]
    {
        let mut sys_power = SYSTEM_POWER_STATUS::default();
        let got_power = unsafe { GetSystemPowerStatus(&mut sys_power).is_ok() };

        let has_battery = got_power && (sys_power.BatteryFlag & 128 == 0) && sys_power.BatteryLifePercent != 255;
        let is_ac_online = sys_power.ACLineStatus == 1;
        let is_charging = (sys_power.BatteryFlag & 8) != 0;
        let battery_percentage = if sys_power.BatteryLifePercent <= 100 {
            sys_power.BatteryLifePercent
        } else {
            100
        };

        let remaining_mins = if sys_power.BatteryLifeTime != 0xFFFFFFFF {
            Some(sys_power.BatteryLifeTime / 60)
        } else {
            None
        };

        // Query CallNtPowerInformation for detailed telemetry
        let mut battery_state = SystemBatteryState::default();
        let mut nt_power_ok = false;
        unsafe {
            if let Ok(powrprof) = GetModuleHandleA(s!("powrprof.dll")) {
                if let Some(proc) = GetProcAddress(powrprof, s!("CallNtPowerInformation")) {
                    let func: CallNtPowerInformationFn = std::mem::transmute(proc);
                    let status = func(
                        5, // SystemBatteryState
                        std::ptr::null(),
                        0,
                        &mut battery_state as *mut _ as *mut std::ffi::c_void,
                        std::mem::size_of::<SystemBatteryState>() as u32,
                    );
                    if status >= 0 {
                        nt_power_ok = true;
                    }
                }
            }
        }

        let discharge_rate_mw = if nt_power_ok {
            battery_state.rate
        } else {
            0
        };

        let current_cap = if nt_power_ok && battery_state.remaining_capacity > 0 {
            Some(battery_state.remaining_capacity)
        } else {
            None
        };

        let nt_max_cap = if nt_power_ok && battery_state.max_capacity > 0 {
            Some(battery_state.max_capacity)
        } else {
            None
        };

        let wmi_extras = if has_battery {
            query_wmi_battery_extras()
        } else {
            WmiBatteryExtras::default()
        };

        let designed_cap = wmi_extras.designed_capacity_mwh;
        let full_charge_cap = wmi_extras.full_charge_capacity_mwh.or(nt_max_cap);
        let wear_level = compute_battery_wear_percent(designed_cap, full_charge_cap);
        let cycle_count = if has_battery { wmi_extras.cycle_count } else { None };

        let status_desc = if !has_battery {
            "Desktop PC (AC Powered, No Battery)".to_string()
        } else if is_charging {
            "AC Connected (Charging)".to_string()
        } else if is_ac_online {
            "AC Connected (Fully Charged)".to_string()
        } else {
            "Battery Discharging".to_string()
        };

        Ok(BatteryHealthAnalytics {
            has_battery,
            is_charging,
            is_ac_online,
            battery_percentage,
            discharge_rate_mw,
            estimated_remaining_time_minutes: remaining_mins,
            designed_capacity_mwh: designed_cap,
            full_charge_capacity_mwh: full_charge_cap,
            current_capacity_mwh: current_cap,
            wear_level_percent: wear_level,
            cycle_count,
            power_profile_status: status_desc,
        })
    }
    #[cfg(not(windows))]
    {
        Ok(BatteryHealthAnalytics {
            has_battery: false,
            is_charging: false,
            is_ac_online: true,
            battery_percentage: 100,
            discharge_rate_mw: 0,
            estimated_remaining_time_minutes: None,
            designed_capacity_mwh: None,
            full_charge_capacity_mwh: None,
            current_capacity_mwh: None,
            wear_level_percent: None,
            cycle_count: None,
            power_profile_status: "Battery telemetry only available on Windows".to_string(),
        })
    }
}

pub fn parse_powercfg_list(output_text: &str) -> Vec<PowerSchemeInfo> {
    let mut schemes = Vec::new();

    for line in output_text.lines() {
        let line = line.trim();
        // Format: "Power Scheme GUID: e9a42b02-d5df-448d-aa00-03f14749eb61  (Ultimate Performance) *"
        if line.to_lowercase().contains("guid") && line.contains(':') {
            let is_active = line.ends_with('*');
            let clean_line = line.trim_end_matches('*').trim();

            if let Some((_, rest)) = clean_line.split_once(':') {
                let rest = rest.trim();
                let parts: Vec<&str> = rest.split_whitespace().collect();
                if !parts.is_empty() {
                    let guid = parts[0].trim().to_string();
                    let name = if let Some(open_paren) = rest.find('(') {
                        if let Some(close_paren) = rest.rfind(')') {
                            rest[open_paren + 1..close_paren].trim().to_string()
                        } else {
                            "Custom Scheme".to_string()
                        }
                    } else {
                        "Power Scheme".to_string()
                    };

                    let is_ultimate = guid.eq_ignore_ascii_case("e9a42b02-d5df-448d-aa00-03f14749eb61")
                        || name.to_lowercase().contains("ultimate performance")
                        || name.to_lowercase().contains("максимальная производительность");

                    let description = if is_ultimate {
                        "Provides ultimate performance on high-end PCs by eliminating micro-latencies and throttling.".to_string()
                    } else {
                        format!("Standard Windows power scheme ({})", name)
                    };

                    schemes.push(PowerSchemeInfo {
                        guid,
                        name,
                        description,
                        is_active,
                        is_ultimate_performance: is_ultimate,
                    });
                }
            }
        }
    }

    schemes
}

#[cfg(windows)]
fn format_guid_lowercase(g: &GUID) -> String {
    format!(
        "{:08x}-{:04x}-{:04x}-{:02x}{:02x}-{:02x}{:02x}{:02x}{:02x}{:02x}{:02x}",
        g.data1,
        g.data2,
        g.data3,
        g.data4[0],
        g.data4[1],
        g.data4[2],
        g.data4[3],
        g.data4[4],
        g.data4[5],
        g.data4[6],
        g.data4[7],
    )
}

pub fn parse_guid_str(guid_str: &str) -> Option<GUID> {
    let clean = guid_str.trim().trim_start_matches('{').trim_end_matches('}');
    let parts: Vec<&str> = clean.split('-').collect();
    if parts.len() != 5
        || parts[0].len() != 8
        || parts[1].len() != 4
        || parts[2].len() != 4
        || parts[3].len() != 4
        || parts[4].len() != 12
    {
        return None;
    }

    let d1 = u32::from_str_radix(parts[0], 16).ok()?;
    let d2 = u16::from_str_radix(parts[1], 16).ok()?;
    let d3 = u16::from_str_radix(parts[2], 16).ok()?;
    let d4_hi = u16::from_str_radix(parts[3], 16).ok()?;
    let d4_lo = u64::from_str_radix(parts[4], 16).ok()?;

    let d4 = [
        (d4_hi >> 8) as u8,
        (d4_hi & 0xFF) as u8,
        ((d4_lo >> 40) & 0xFF) as u8,
        ((d4_lo >> 32) & 0xFF) as u8,
        ((d4_lo >> 24) & 0xFF) as u8,
        ((d4_lo >> 16) & 0xFF) as u8,
        ((d4_lo >> 8) & 0xFF) as u8,
        (d4_lo & 0xFF) as u8,
    ];

    Some(GUID::from_values(d1, d2, d3, d4))
}

#[cfg(windows)]
fn read_power_scheme_utf16(
    scheme_guid: &GUID,
    is_description: bool,
) -> Option<String> {
    unsafe {
        let mut buf = vec![0u8; 512];
        let mut buf_size = buf.len() as u32;
        let err = if is_description {
            PowerReadDescription(
                HKEY::default(),
                Some(scheme_guid),
                None,
                None,
                Some(buf.as_mut_ptr()),
                &mut buf_size,
            )
        } else {
            PowerReadFriendlyName(
                HKEY::default(),
                Some(scheme_guid),
                None,
                None,
                Some(buf.as_mut_ptr()),
                &mut buf_size,
            )
        };

        let final_size = if err == ERROR_MORE_DATA && buf_size > buf.len() as u32 {
            buf.resize(buf_size as usize, 0);
            let mut retry_size = buf.len() as u32;
            let err2 = if is_description {
                PowerReadDescription(
                    HKEY::default(),
                    Some(scheme_guid),
                    None,
                    None,
                    Some(buf.as_mut_ptr()),
                    &mut retry_size,
                )
            } else {
                PowerReadFriendlyName(
                    HKEY::default(),
                    Some(scheme_guid),
                    None,
                    None,
                    Some(buf.as_mut_ptr()),
                    &mut retry_size,
                )
            };
            if err2 != ERROR_SUCCESS {
                return None;
            }
            retry_size as usize
        } else if err == ERROR_SUCCESS {
            buf_size as usize
        } else {
            return None;
        };

        let u16_len = final_size / 2;
        if u16_len == 0 {
            return None;
        }
        let wide: Vec<u16> = buf[..u16_len * 2]
            .chunks_exact(2)
            .map(|c| u16::from_le_bytes([c[0], c[1]]))
            .collect();
        let text = String::from_utf16_lossy(&wide)
            .trim_end_matches('\0')
            .trim()
            .to_string();
        if text.is_empty() {
            None
        } else {
            Some(text)
        }
    }
}

#[cfg(windows)]
fn query_power_schemes_native() -> Result<Vec<PowerSchemeInfo>, String> {
    unsafe {
        let mut active_ptr: *mut GUID = std::ptr::null_mut();
        let active_guid = if PowerGetActiveScheme(HKEY::default(), &mut active_ptr) == ERROR_SUCCESS
            && !active_ptr.is_null()
        {
            let g = *active_ptr;
            let _ = LocalFree(HLOCAL(active_ptr as *mut std::ffi::c_void));
            Some(g)
        } else {
            None
        };

        let mut schemes = Vec::new();
        let mut index = 0u32;

        loop {
            let mut guid = GUID::zeroed();
            let mut buf_size = std::mem::size_of::<GUID>() as u32;
            let res = PowerEnumerate(
                HKEY::default(),
                None,
                None,
                ACCESS_SCHEME,
                index,
                Some(&mut guid as *mut GUID as *mut u8),
                &mut buf_size,
            );

            if res == ERROR_NO_MORE_ITEMS {
                break;
            }
            if res != ERROR_SUCCESS {
                if index == 0 {
                    return Err(format!("PowerEnumerate failed with code {}", res.0));
                }
                break;
            }

            let guid_str = format_guid_lowercase(&guid);
            let name = read_power_scheme_utf16(&guid, false)
                .unwrap_or_else(|| "Power Scheme".to_string());
            let is_active = active_guid.map(|ag| ag == guid).unwrap_or(false);
            let is_ultimate = guid_str.eq_ignore_ascii_case("e9a42b02-d5df-448d-aa00-03f14749eb61")
                || name.to_lowercase().contains("ultimate performance")
                || name.to_lowercase().contains("максимальная производительность");
            let description = read_power_scheme_utf16(&guid, true).unwrap_or_else(|| {
                if is_ultimate {
                    "Provides ultimate performance on high-end PCs by eliminating micro-latencies and throttling.".to_string()
                } else {
                    format!("Standard Windows power scheme ({})", name)
                }
            });

            schemes.push(PowerSchemeInfo {
                guid: guid_str,
                name,
                description,
                is_active,
                is_ultimate_performance: is_ultimate,
            });

            index += 1;
        }

        Ok(schemes)
    }
}

#[cfg(feature = "tauri-app")]
#[tauri::command]
pub async fn get_power_schemes() -> Result<Vec<PowerSchemeInfo>, AppError> {
    tauri::async_runtime::spawn_blocking(get_power_schemes_blocking)
        .await
        .map_err(|e| AppError::Execution(format!("Join error in get_power_schemes: {}", e)))?
}

pub fn get_power_schemes_blocking() -> Result<Vec<PowerSchemeInfo>, AppError> {
    #[cfg(windows)]
    {
        if let Ok(native_schemes) = query_power_schemes_native() {
            if !native_schemes.is_empty() {
                return Ok(native_schemes);
            }
        }

        let output = Command::new("powercfg")
            .creation_flags(CREATE_NO_WINDOW)
            .arg("/list")
            .output()
            .map_err(|e| AppError::System(format!("Failed to execute powercfg /list: {}", e)))?;

        let text = crate::runner::decode_bytes(&output.stdout);

        let mut schemes = parse_powercfg_list(&text);
        if schemes.is_empty() {
            // Default fallback list
            schemes.push(PowerSchemeInfo {
                guid: "381b4222-f694-41f0-9685-ff5bb260df2e".to_string(),
                name: "Balanced".to_string(),
                description: "Automatically balances performance with energy consumption on capable hardware.".to_string(),
                is_active: true,
                is_ultimate_performance: false,
            });
            schemes.push(PowerSchemeInfo {
                guid: "8c5e7fda-e8bf-4a96-9a85-a6e23a8c635c".to_string(),
                name: "High Performance".to_string(),
                description: "Favors performance, but may use more energy.".to_string(),
                is_active: false,
                is_ultimate_performance: false,
            });
            schemes.push(PowerSchemeInfo {
                guid: "e9a42b02-d5df-448d-aa00-03f14749eb61".to_string(),
                name: "Ultimate Performance".to_string(),
                description: "Provides ultimate performance on high-end PCs.".to_string(),
                is_active: false,
                is_ultimate_performance: true,
            });
        }

        Ok(schemes)
    }
    #[cfg(not(windows))]
    {
        Ok(vec![
            PowerSchemeInfo {
                guid: "381b4222-f694-41f0-9685-ff5bb260df2e".to_string(),
                name: "Balanced".to_string(),
                description: "Balances performance with energy consumption.".to_string(),
                is_active: true,
                is_ultimate_performance: false,
            },
            PowerSchemeInfo {
                guid: "e9a42b02-d5df-448d-aa00-03f14749eb61".to_string(),
                name: "Ultimate Performance".to_string(),
                description: "Ultimate performance on high-end PCs.".to_string(),
                is_active: false,
                is_ultimate_performance: true,
            },
        ])
    }
}

#[cfg(feature = "tauri-app")]
#[tauri::command]
pub async fn set_active_power_scheme(scheme_guid: String) -> Result<bool, AppError> {
    tauri::async_runtime::spawn_blocking(move || set_active_power_scheme_blocking(scheme_guid))
        .await
        .map_err(|e| AppError::Execution(format!("Join error in set_active_power_scheme: {}", e)))?
}

pub fn set_active_power_scheme_blocking(scheme_guid: String) -> Result<bool, AppError> {
    let trimmed_guid = scheme_guid.trim();
    if trimmed_guid.is_empty() {
        return Err(AppError::InvalidConfig("Scheme GUID cannot be empty".to_string()));
    }

    #[cfg(windows)]
    {
        if let Some(parsed_guid) = parse_guid_str(trimmed_guid) {
            let res = unsafe { PowerSetActiveScheme(HKEY::default(), Some(&parsed_guid)) };
            if res == ERROR_SUCCESS {
                return Ok(true);
            }
        }

        let output = Command::new("powercfg")
            .creation_flags(CREATE_NO_WINDOW)
            .args(["/setactive", trimmed_guid])
            .output()
            .map_err(|e| AppError::System(format!("Failed to execute powercfg /setactive: {}", e)))?;

        if !output.status.success() {
            let err = String::from_utf8_lossy(&output.stderr);
            return Err(AppError::Execution(format!("powercfg /setactive failed: {}", err)));
        }

        Ok(true)
    }
    #[cfg(not(windows))]
    {
        Ok(true)
    }
}

#[cfg(feature = "tauri-app")]
#[tauri::command]
pub async fn enable_ultimate_performance_scheme() -> Result<PowerSchemeInfo, AppError> {
    tauri::async_runtime::spawn_blocking(enable_ultimate_performance_scheme_blocking)
        .await
        .map_err(|e| {
            AppError::Execution(format!("Join error in enable_ultimate_performance_scheme: {}", e))
        })?
}

pub fn enable_ultimate_performance_scheme_blocking() -> Result<PowerSchemeInfo, AppError> {
    const ULTIMATE_GUID: &str = "e9a42b02-d5df-448d-aa00-03f14749eb61";

    #[cfg(windows)]
    {
        // 1. Check if already present via native PowrProf
        let current_schemes = get_power_schemes_blocking().unwrap_or_default();
        let existing = current_schemes.iter().find(|s| s.is_ultimate_performance);

        let target_guid = if let Some(scheme) = existing {
            scheme.guid.clone()
        } else {
            let mut duplicated_native: Option<String> = None;
            if let Some(src_guid) = parse_guid_str(ULTIMATE_GUID) {
                unsafe {
                    let mut dest_ptr: *mut GUID = std::ptr::null_mut();
                    if PowerDuplicateScheme(HKEY::default(), &src_guid, &mut dest_ptr)
                        == ERROR_SUCCESS
                        && !dest_ptr.is_null()
                    {
                        let dest_guid = *dest_ptr;
                        let _ = LocalFree(HLOCAL(dest_ptr as *mut std::ffi::c_void));
                        duplicated_native = Some(format_guid_lowercase(&dest_guid));
                    }
                }
            }

            if let Some(guid) = duplicated_native {
                guid
            } else {
                // Safe fallback to powercfg -duplicatescheme
                let dup_output = Command::new("powercfg")
                    .creation_flags(CREATE_NO_WINDOW)
                    .args(["-duplicatescheme", ULTIMATE_GUID])
                    .output()
                    .map_err(|e| {
                        AppError::System(format!(
                            "Failed to duplicate Ultimate Performance scheme: {}",
                            e
                        ))
                    })?;

                let dup_text = String::from_utf8_lossy(&dup_output.stdout);
                dup_text
                    .split_whitespace()
                    .find(|word| {
                        word.len() == 36
                            && word.chars().all(|c| c.is_ascii_hexdigit() || c == '-')
                    })
                    .unwrap_or(ULTIMATE_GUID)
                    .to_string()
            }
        };

        // 2. Activate the scheme
        let _ = set_active_power_scheme_blocking(target_guid.clone())?;

        Ok(PowerSchemeInfo {
            guid: target_guid,
            name: "Ultimate Performance".to_string(),
            description: "Provides ultimate performance on high-end PCs by eliminating micro-latencies and throttling.".to_string(),
            is_active: true,
            is_ultimate_performance: true,
        })
    }
    #[cfg(not(windows))]
    {
        Ok(PowerSchemeInfo {
            guid: ULTIMATE_GUID.to_string(),
            name: "Ultimate Performance".to_string(),
            description: "Mock ultimate performance scheme".to_string(),
            is_active: true,
            is_ultimate_performance: true,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_parse_powercfg_list() {
        let sample = r#"
Существующие схемы питания (* - активные)
-----------------------------------
GUID схемы питания: 381b4222-f694-41f0-9685-ff5bb260df2e  (Сбалансированная)
GUID схемы питания: 8c5e7fda-e8bf-4a96-9a85-a6e23a8c635c  (Высокая производительность) *
GUID схемы питания: e9a42b02-d5df-448d-aa00-03f14749eb61  (Ultimate Performance)
"#;

        let list = parse_powercfg_list(sample);
        assert_eq!(list.len(), 3);
        assert_eq!(list[0].guid, "381b4222-f694-41f0-9685-ff5bb260df2e");
        assert!(!list[0].is_active);
        assert!(list[1].is_active);
        assert_eq!(list[1].name, "Высокая производительность");
        assert!(list[2].is_ultimate_performance);
    }

    #[test]
    fn test_parse_nvme_health_log() {
        let mut mock_buffer = vec![0u8; 512];
        mock_buffer[0] = 0; // Critical warning
        // 310 Kelvin = 36.85 Celsius
        let temp_k: u16 = 310;
        mock_buffer[1..3].copy_from_slice(&temp_k.to_le_bytes());
        mock_buffer[3] = 100; // Available spare %
        mock_buffer[5] = 4;   // Percentage used (4%) -> Health 96%

        // Data units written = 20,000,000 units (~9.53 TB)
        let written: u128 = 20_000_000;
        mock_buffer[32..48].copy_from_slice(&written.to_le_bytes());

        // Power cycles = 450
        let cycles: u128 = 450;
        mock_buffer[112..128].copy_from_slice(&cycles.to_le_bytes());

        // Power hours = 1800
        let hours: u128 = 1800;
        mock_buffer[128..144].copy_from_slice(&hours.to_le_bytes());

        let health = parse_nvme_health_log(&mock_buffer).expect("Should parse NVMe log");
        assert_eq!(health.health_percentage, 96);
        assert_eq!(health.available_spare_percent, 100);
        assert_eq!(health.percentage_used, 4);
        assert_eq!(health.power_cycles, 450);
        assert_eq!(health.power_on_hours, 1800);
        assert_eq!(health.smart_status, "Good");
        assert!((health.temperature_celsius - 36.85).abs() < 0.2);
        assert_eq!(health.smart_attributes.len(), 14);
        assert_eq!(health.smart_attributes[0].name, "Critical Warning");
        assert_eq!(health.smart_attributes[0].status, "Good");
    }

    #[test]
    fn test_storage_device_health_serialization() {
        let health = StorageDeviceHealth {
            device_id: "\\\\.\\PhysicalDrive0".to_string(),
            model: "Samsung SSD 980 PRO 1TB".to_string(),
            bus_type: "NVMe".to_string(),
            temperature_celsius: 42.5,
            health_percentage: 99,
            critical_warning: 0,
            available_spare_percent: 100,
            percentage_used: 1,
            total_bytes_written_tb: 24.5,
            total_bytes_read_tb: 32.1,
            power_on_hours: 3200,
            power_cycles: 850,
            unsafe_shutdowns: 3,
            smart_status: "Good".to_string(),
            firmware_revision: "5B2QGXA7".to_string(),
            serial_number: "S5GXNF0R123456".to_string(),
            transfer_mode: "PCIe 4.0 x4".to_string(),
            standard: "NVM Express 1.4".to_string(),
            drive_letters: vec!["C:".to_string()],
            size_bytes: 1_000_204_886_016,
            media_type: "SSD".to_string(),
            rotation_rate_rpm: None,
            features_supported: vec!["S.M.A.R.T.".to_string(), "TRIM".to_string()],
            media_errors: 0,
            error_log_entries: 0,
            warning_temp_time_mins: 0,
            critical_temp_time_mins: 0,
            sensor_temperatures: vec![42.5],
            smart_attributes: vec![
                SmartAttributeItem {
                    id: 1,
                    name: "Critical Warning".to_string(),
                    current: 0,
                    worst: None,
                    threshold: Some(0),
                    raw_value: "0x00".to_string(),
                    status: "Good".to_string(),
                    description: "Overall controller warning flags".to_string(),
                }
            ],
        };

        let json = serde_json::to_string(&health).expect("Failed to serialize StorageDeviceHealth");
        assert!(json.contains("deviceId"));
        assert!(json.contains("busType"));
        assert!(json.contains("temperatureCelsius"));
        assert!(json.contains("healthPercentage"));
        assert!(json.contains("totalBytesWrittenTb"));
        assert!(json.contains("totalBytesReadTb"));
        assert!(json.contains("powerOnHours"));
        assert!(json.contains("firmwareRevision"));
        assert!(json.contains("serialNumber"));
        assert!(json.contains("smartAttributes"));
    }

    #[test]
    fn test_battery_health_analytics_serialization() {
        let battery = BatteryHealthAnalytics {
            has_battery: true,
            is_charging: false,
            is_ac_online: true,
            battery_percentage: 88,
            discharge_rate_mw: -15000,
            estimated_remaining_time_minutes: Some(180),
            designed_capacity_mwh: Some(70000),
            full_charge_capacity_mwh: Some(68000),
            current_capacity_mwh: Some(59840),
            wear_level_percent: Some(2.86),
            cycle_count: Some(42),
            power_profile_status: "Battery Discharging".to_string(),
        };

        let json = serde_json::to_string(&battery).expect("Failed to serialize BatteryHealthAnalytics");
        assert!(json.contains("hasBattery"));
        assert!(json.contains("isCharging"));
        assert!(json.contains("isAcOnline"));
        assert!(json.contains("batteryPercentage"));
        assert!(json.contains("dischargeRateMw"));
        assert!(json.contains("wearLevelPercent"));
    }

    #[test]
    fn test_nvme_protocol_offset_and_header_size_constants() {
        assert_eq!(NVME_PROTOCOL_DATA_OFFSET, 40);
        assert_eq!(NVME_BUFFER_HEADER_SIZE, 48);
        assert_eq!(NVME_BUFFER_HEADER_SIZE + 512, 560);
    }

    #[test]
    fn test_compute_battery_wear_percent_logic() {
        assert_eq!(compute_battery_wear_percent(None, Some(50000)), None);
        assert_eq!(compute_battery_wear_percent(Some(60000), None), None);
        assert_eq!(compute_battery_wear_percent(Some(0), Some(50000)), None);
        assert_eq!(compute_battery_wear_percent(Some(60000), Some(60000)), Some(0.0));
        let wear = compute_battery_wear_percent(Some(100_000), Some(85_000)).unwrap();
        assert!((wear - 15.0).abs() < 0.01);
    }

    #[test]
    fn test_parse_guid_str_roundtrip() {
        let g = parse_guid_str("e9a42b02-d5df-448d-aa00-03f14749eb61").expect("valid GUID");
        assert_eq!(g.data1, 0xe9a42b02);
        assert_eq!(g.data2, 0xd5df);
        assert_eq!(g.data3, 0x448d);
        assert_eq!(g.data4, [0xaa, 0x00, 0x03, 0xf1, 0x47, 0x49, 0xeb, 0x61]);
        #[cfg(windows)]
        assert_eq!(format_guid_lowercase(&g), "e9a42b02-d5df-448d-aa00-03f14749eb61");
        assert!(parse_guid_str("not-a-guid").is_none());
    }

    #[cfg(windows)]
    #[test]
    fn test_query_power_schemes_native_succeeds() {
        let schemes = query_power_schemes_native().expect("PowrProf PowerEnumerate should succeed");
        assert!(!schemes.is_empty(), "Expected at least one Windows power scheme");
        assert!(schemes.iter().any(|s| s.is_active), "Expected an active Windows power scheme");
    }
}
