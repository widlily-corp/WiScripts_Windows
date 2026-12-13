use super::sensors::{classify_sensor, is_valid_temperature, TemperatureSensorInfo};

#[cfg(target_os = "windows")]
mod native_wmi {
    use super::*;
    use std::collections::HashMap;
    use std::sync::{mpsc, Once, OnceLock};
    use windows::core::{BSTR, HSTRING, PCWSTR, VARIANT};
    use windows::Win32::System::Com::{
        CoCreateInstance, CoInitializeEx, CoInitializeSecurity, CoSetProxyBlanket, CoUninitialize,
        CLSCTX_INPROC_SERVER, COINIT_MULTITHREADED, EOAC_NONE, RPC_C_AUTHN_LEVEL_CALL,
        RPC_C_AUTHN_LEVEL_DEFAULT, RPC_C_IMP_LEVEL_IMPERSONATE, SAFEARRAY,
    };
    use windows::Win32::System::Ole::{
        SafeArrayAccessData, SafeArrayGetLBound, SafeArrayGetUBound, SafeArrayUnaccessData,
    };
    use windows::Win32::System::Variant::{
        VT_ARRAY, VT_BSTR, VT_EMPTY, VT_I1, VT_I2, VT_I4, VT_I8, VT_NULL, VT_R4, VT_R8, VT_UI1,
        VT_UI2, VT_UI4, VT_UI8,
    };
    use windows::Win32::System::Wmi::{
        IEnumWbemClassObject, IWbemClassObject, IWbemLocator, IWbemServices, WbemLocator,
        WBEM_FLAG_FORWARD_ONLY, WBEM_FLAG_RETURN_IMMEDIATELY,
    };

    const RPC_E_CHANGED_MODE_HR: i32 = 0x80010106u32 as i32;
    const RPC_E_TOO_LATE_HR: i32 = 0x80010119u32 as i32;
    const RPC_C_AUTHN_WINNT: u32 = 10;
    const RPC_C_AUTHZ_NONE: u32 = 0;
    const WMI_ROW_TIMEOUT_MS: i32 = 1500;

    static COM_SECURITY_INIT: Once = Once::new();

    /// RAII guard for COM initialization on a thread.
    /// Handles `RPC_E_CHANGED_MODE` gracefully without calling `CoUninitialize` on foreign apartments.
    pub struct ComGuard {
        should_uninit: bool,
    }

    impl ComGuard {
        pub fn init() -> Result<Self, String> {
            unsafe {
                let hr = CoInitializeEx(None, COINIT_MULTITHREADED);
                let should_uninit = if hr.is_ok() {
                    true
                } else if hr.0 == RPC_E_CHANGED_MODE_HR {
                    false
                } else {
                    return Err(format!("CoInitializeEx failed: 0x{:08X}", hr.0 as u32));
                };

                COM_SECURITY_INIT.call_once(|| {
                    let sec_hr = CoInitializeSecurity(
                        None,
                        -1,
                        None,
                        None,
                        RPC_C_AUTHN_LEVEL_DEFAULT,
                        RPC_C_IMP_LEVEL_IMPERSONATE,
                        None,
                        EOAC_NONE,
                        None,
                    );
                    if let Err(err) = sec_hr {
                        if err.code().0 != RPC_E_TOO_LATE_HR {
                            log::debug!("[WMI COM] CoInitializeSecurity notice: {:?}", err);
                        }
                    }
                });

                Ok(Self { should_uninit })
            }
        }
    }

    impl Drop for ComGuard {
        fn drop(&mut self) {
            if self.should_uninit {
                unsafe {
                    CoUninitialize();
                }
            }
        }
    }

    struct WmiConnection {
        services: HashMap<&'static str, IWbemServices>,
        locator: IWbemLocator,
        // Drop COM apartment guard last, after all COM interfaces are released.
        _com: ComGuard,
    }

    impl WmiConnection {
        fn new() -> Result<Self, String> {
            let com = ComGuard::init()?;
            let locator: IWbemLocator =
                unsafe { CoCreateInstance(&WbemLocator, None, CLSCTX_INPROC_SERVER) }
                    .map_err(|e| format!("CoCreateInstance(WbemLocator) failed: {:?}", e))?;
            Ok(Self {
                services: HashMap::new(),
                locator,
                _com: com,
            })
        }

        fn connect(&mut self, namespace: &'static str) -> Result<IWbemServices, String> {
            if let Some(svc) = self.services.get(namespace) {
                return Ok(svc.clone());
            }
            let ns_bstr = BSTR::from(namespace);
            let svc = unsafe {
                self.locator
                    .ConnectServer(&ns_bstr, &BSTR::new(), &BSTR::new(), &BSTR::new(), 0, &BSTR::new(), None)
            }
            .map_err(|e| format!("ConnectServer({}) failed: {:?}", namespace, e))?;

            unsafe {
                let _ = CoSetProxyBlanket(
                    &svc,
                    RPC_C_AUTHN_WINNT,
                    RPC_C_AUTHZ_NONE,
                    None,
                    RPC_C_AUTHN_LEVEL_CALL,
                    RPC_C_IMP_LEVEL_IMPERSONATE,
                    None,
                    EOAC_NONE,
                );
            }

            self.services.insert(namespace, svc.clone());
            Ok(svc)
        }

        fn exec_query(
            &mut self,
            namespace: &'static str,
            wql: &str,
        ) -> Result<Vec<IWbemClassObject>, String> {
            let wql_lang = BSTR::from("WQL");
            let query_bstr = BSTR::from(wql);
            let flags = WBEM_FLAG_FORWARD_ONLY | WBEM_FLAG_RETURN_IMMEDIATELY;

            let svc = self.connect(namespace)?;
            let enumerator = match unsafe { svc.ExecQuery(&wql_lang, &query_bstr, flags, None) } {
                Ok(e) => e,
                Err(_) => {
                    // Cached WMI service proxy may have gone stale; reconnect once.
                    self.services.remove(namespace);
                    let svc = self.connect(namespace)?;
                    unsafe { svc.ExecQuery(&wql_lang, &query_bstr, flags, None) }
                        .map_err(|e| format!("ExecQuery({}) failed: {:?}", wql, e))?
                }
            };

            Ok(collect_enum_objects(&enumerator))
        }
    }

    fn collect_enum_objects(enumerator: &IEnumWbemClassObject) -> Vec<IWbemClassObject> {
        let mut results = Vec::new();
        loop {
            let mut batch: [Option<IWbemClassObject>; 16] = Default::default();
            let mut returned: u32 = 0;
            let hr = unsafe { enumerator.Next(WMI_ROW_TIMEOUT_MS, &mut batch, &mut returned) };
            for item in batch.into_iter().take(returned as usize).flatten() {
                results.push(item);
            }
            if hr.is_err() || returned == 0 || hr.0 == 1 {
                break;
            }
        }
        results
    }

    fn get_prop_variant(obj: &IWbemClassObject, name: &str) -> Option<VARIANT> {
        let hname = HSTRING::from(name);
        let mut val = VARIANT::new();
        unsafe {
            obj.Get(PCWSTR(hname.as_ptr()), 0, &mut val, None, None)
                .ok()?;
        }
        let vt = unsafe { val.as_raw().Anonymous.Anonymous.vt };
        if vt == VT_EMPTY.0 || vt == VT_NULL.0 {
            return None;
        }
        Some(val)
    }

    fn get_prop_string(obj: &IWbemClassObject, name: &str) -> Option<String> {
        let var = get_prop_variant(obj, name)?;
        BSTR::try_from(&var)
            .ok()
            .map(|b| b.to_string())
            .filter(|s| !s.is_empty())
    }

    fn get_prop_f32(obj: &IWbemClassObject, name: &str) -> Option<f32> {
        let var = get_prop_variant(obj, name)?;
        let raw = var.as_raw();
        unsafe {
            let vt = raw.Anonymous.Anonymous.vt;
            let val = &raw.Anonymous.Anonymous.Anonymous;
            match vt {
                v if v == VT_I1.0 => Some(val.cVal as f32),
                v if v == VT_UI1.0 => Some(val.bVal as f32),
                v if v == VT_I2.0 => Some(val.iVal as f32),
                v if v == VT_UI2.0 => Some(val.uiVal as f32),
                v if v == VT_I4.0 => Some(val.lVal as f32),
                v if v == VT_UI4.0 => Some(val.ulVal as f32),
                v if v == VT_I8.0 => Some(val.llVal as f32),
                v if v == VT_UI8.0 => Some(val.ullVal as f32),
                v if v == VT_R4.0 => Some(val.fltVal),
                v if v == VT_R8.0 => Some(val.dblVal as f32),
                v if v == VT_BSTR.0 => BSTR::try_from(&var)
                    .ok()
                    .and_then(|b| b.to_string().trim().parse::<f32>().ok()),
                _ => f64::try_from(&var).ok().map(|d| d as f32),
            }
        }
    }

    fn get_prop_u16(obj: &IWbemClassObject, name: &str) -> Option<u16> {
        let var = get_prop_variant(obj, name)?;
        u16::try_from(&var).ok().or_else(|| get_prop_f32(obj, name).map(|v| v as u16))
    }

    fn get_prop_byte_array(obj: &IWbemClassObject, name: &str) -> Option<Vec<u8>> {
        let var = get_prop_variant(obj, name)?;
        let raw = var.as_raw();
        unsafe {
            let vt = raw.Anonymous.Anonymous.vt;
            if (vt & VT_ARRAY.0) == 0 || (vt & 0x0FFF) != VT_UI1.0 {
                return None;
            }
            let psa = raw.Anonymous.Anonymous.Anonymous.parray as *const SAFEARRAY;
            if psa.is_null() {
                return None;
            }
            let lbound = SafeArrayGetLBound(psa, 1).ok()?;
            let ubound = SafeArrayGetUBound(psa, 1).ok()?;
            if ubound < lbound {
                return Some(Vec::new());
            }
            let len = (ubound - lbound + 1) as usize;
            let mut data_ptr: *mut std::ffi::c_void = std::ptr::null_mut();
            SafeArrayAccessData(psa, &mut data_ptr).ok()?;
            let bytes = if data_ptr.is_null() || len == 0 {
                Vec::new()
            } else {
                std::slice::from_raw_parts(data_ptr as *const u8, len).to_vec()
            };
            let _ = SafeArrayUnaccessData(psa);
            Some(bytes)
        }
    }

    enum WmiJob {
        AllThermalZones(mpsc::SyncSender<Result<Vec<TemperatureSensorInfo>, ()>>),
        AcpiThermalOnly(mpsc::SyncSender<Result<Vec<TemperatureSensorInfo>, ()>>),
        PerfThermalOnly(mpsc::SyncSender<Result<Vec<TemperatureSensorInfo>, ()>>),
        TempProbeOnly(mpsc::SyncSender<Result<Vec<TemperatureSensorInfo>, ()>>),
        PhysicalStorage(mpsc::SyncSender<Result<Vec<TemperatureSensorInfo>, ()>>),
    }

    static WMI_TX: OnceLock<Option<mpsc::Sender<WmiJob>>> = OnceLock::new();

    fn get_wmi_worker() -> Option<&'static mpsc::Sender<WmiJob>> {
        WMI_TX
            .get_or_init(|| {
                let (tx, rx) = mpsc::channel::<WmiJob>();
                let (ready_tx, ready_rx) = mpsc::sync_channel::<bool>(1);

                let spawn_res = std::thread::Builder::new()
                    .name("wmi-sensor-worker".to_string())
                    .spawn(move || {
                        let mut conn = match WmiConnection::new() {
                            Ok(c) => {
                                let _ = ready_tx.send(true);
                                c
                            }
                            Err(e) => {
                                log::warn!("[WMI COM] Worker initialization failed: {}", e);
                                let _ = ready_tx.send(false);
                                return;
                            }
                        };

                        while let Ok(job) = rx.recv() {
                            match job {
                                WmiJob::AllThermalZones(reply) => {
                                    let _ = reply.send(run_all_thermal_zones(&mut conn));
                                }
                                WmiJob::AcpiThermalOnly(reply) => {
                                    let _ = reply.send(run_acpi_wmi_only(&mut conn));
                                }
                                WmiJob::PerfThermalOnly(reply) => {
                                    let _ = reply.send(run_perf_thermal_only(&mut conn));
                                }
                                WmiJob::TempProbeOnly(reply) => {
                                    let _ = reply.send(run_temp_probe_only(&mut conn));
                                }
                                WmiJob::PhysicalStorage(reply) => {
                                    let _ = reply.send(run_physical_storage(&mut conn));
                                }
                            }
                        }
                    });

                if spawn_res.is_err() {
                    return None;
                }
                if ready_rx.recv().unwrap_or(false) {
                    Some(tx)
                } else {
                    None
                }
            })
            .as_ref()
    }

    fn run_acpi_wmi_only(conn: &mut WmiConnection) -> Result<Vec<TemperatureSensorInfo>, ()> {
        let mut sensors = Vec::new();
        let rows = match conn.exec_query(
            "root\\wmi",
            "SELECT InstanceName, CurrentTemperature FROM MSAcpi_ThermalZoneTemperature",
        ) {
            Ok(r) => r,
            Err(_) => {
                // Verify WMI itself is reachable via root\cimv2 before deciding PS fallback.
                return if conn.connect("root\\cimv2").is_ok() {
                    Ok(sensors)
                } else {
                    Err(())
                };
            }
        };

        for (idx, obj) in rows.iter().enumerate() {
            let instance_name =
                get_prop_string(obj, "InstanceName").unwrap_or_else(|| "ThermalZone".to_string());
            if let Some(raw_deci_k) = get_prop_f32(obj, "CurrentTemperature") {
                if (2000.0..=4000.0).contains(&raw_deci_k) {
                    let celsius = deci_kelvin_to_celsius(raw_deci_k);
                    if is_valid_temperature(celsius) {
                        sensors.push(TemperatureSensorInfo {
                            id: format!("acpi_thermal_zone_{}", idx),
                            name: format!("ACPI Thermal Zone {}", idx),
                            label: format!("{} ({:.1}°C)", instance_name, celsius),
                            temperature_celsius: celsius,
                            sensor_type: "cpu".to_string(),
                            provider: "ACPI Thermal Zone".to_string(),
                        });
                    }
                }
            }
        }
        Ok(sensors)
    }

    fn run_perf_thermal_only(conn: &mut WmiConnection) -> Result<Vec<TemperatureSensorInfo>, ()> {
        let mut sensors = Vec::new();
        let rows = conn
            .exec_query(
                "root\\cimv2",
                "SELECT Name, Temperature FROM Win32_PerfFormattedData_Counters_ThermalZoneInformation",
            )
            .map_err(|_| ())?;

        for (idx, obj) in rows.iter().enumerate() {
            let raw_name =
                get_prop_string(obj, "Name").unwrap_or_else(|| "ThermalZone".to_string());
            let clean_name = raw_name
                .trim_start_matches("\\Thermal Zone Information(")
                .trim_end_matches(")\\Temperature")
                .replace(['\\', '/', '(', ')', '"'], "");

            if let Some(raw_temp) = get_prop_f32(obj, "Temperature") {
                if let Some(celsius) = parse_perf_thermal_zone_value(raw_temp) {
                    sensors.push(TemperatureSensorInfo {
                        id: format!("perf_thermal_zone_{}", idx),
                        name: format!("Thermal Zone {}", clean_name),
                        label: format!("ACPI PerfZone - {} ({:.1}°C)", clean_name, celsius),
                        temperature_celsius: celsius,
                        sensor_type: "cpu".to_string(),
                        provider: "Thermal Zone (root\\cimv2)".to_string(),
                    });
                }
            }
        }
        Ok(sensors)
    }

    fn run_temp_probe_only(conn: &mut WmiConnection) -> Result<Vec<TemperatureSensorInfo>, ()> {
        let mut sensors = Vec::new();
        let rows = conn
            .exec_query(
                "root\\cimv2",
                "SELECT DeviceID, Name, CurrentReading FROM Win32_TemperatureProbe",
            )
            .map_err(|_| ())?;

        for (idx, obj) in rows.iter().enumerate() {
            let device_id = get_prop_string(obj, "DeviceID").unwrap_or_default();
            let name =
                get_prop_string(obj, "Name").unwrap_or_else(|| "Temperature Probe".to_string());
            if let Some(reading) = get_prop_f32(obj, "CurrentReading") {
                let temp_c = if (2000.0..=4000.0).contains(&reading) {
                    deci_kelvin_to_celsius(reading)
                } else if (200.0..=400.0).contains(&reading) {
                    kelvin_to_celsius(reading)
                } else if (100.0..=1200.0).contains(&reading) {
                    reading / 10.0
                } else {
                    reading
                };

                if is_valid_temperature(temp_c) {
                    sensors.push(TemperatureSensorInfo {
                        id: format!("wmi_probe_{}", idx),
                        name: name.clone(),
                        label: format!("{} ({:.1}°C)", name, temp_c),
                        temperature_celsius: temp_c,
                        sensor_type: classify_sensor(&device_id, &name, ""),
                        provider: "Win32_TemperatureProbe".to_string(),
                    });
                }
            }
        }
        Ok(sensors)
    }

    fn run_all_thermal_zones(conn: &mut WmiConnection) -> Result<Vec<TemperatureSensorInfo>, ()> {
        let mut any_ok = false;
        let mut sensors = Vec::new();

        if let Ok(mut acpi) = run_acpi_wmi_only(conn) {
            any_ok = true;
            sensors.append(&mut acpi);
        }
        if let Ok(mut perf) = run_perf_thermal_only(conn) {
            any_ok = true;
            sensors.append(&mut perf);
        }
        if let Ok(mut probe) = run_temp_probe_only(conn) {
            any_ok = true;
            sensors.append(&mut probe);
        }

        if any_ok {
            Ok(sensors)
        } else {
            Err(())
        }
    }

    fn run_physical_storage(conn: &mut WmiConnection) -> Result<Vec<TemperatureSensorInfo>, ()> {
        let mut sensors = Vec::new();
        let mut any_wmi_ok = false;

        // 1. Storage Reliability Counters via root\microsoft\windows\storage
        if let Ok(disks) = conn.exec_query(
            "root\\microsoft\\windows\\storage",
            "SELECT DeviceId, FriendlyName, BusType, ObjectId FROM MSFT_PhysicalDisk",
        ) {
            any_wmi_ok = true;

            // Preload direct counters in case associator queries are unsupported on a provider.
            let direct_temps: HashMap<String, f32> = conn
                .exec_query(
                    "root\\microsoft\\windows\\storage",
                    "SELECT DeviceId, Temperature FROM MSFT_StorageReliabilityCounter",
                )
                .unwrap_or_default()
                .into_iter()
                .filter_map(|obj| {
                    let dev_id = get_prop_string(&obj, "DeviceId")?;
                    let temp = get_prop_f32(&obj, "Temperature")?;
                    Some((dev_id, temp))
                })
                .collect();

            for disk in disks {
                let device_id =
                    get_prop_string(&disk, "DeviceId").unwrap_or_else(|| "0".to_string());
                let name = get_prop_string(&disk, "FriendlyName")
                    .unwrap_or_else(|| "Storage Drive".to_string());
                let bus_type = get_prop_u16(&disk, "BusType")
                    .map(decode_storage_bus_type)
                    .unwrap_or("Disk");

                let mut temp_opt: Option<f32> = None;

                if let Some(obj_id) = get_prop_string(&disk, "ObjectId") {
                    let escaped_id = obj_id.replace('\\', "\\\\").replace('"', "\\\"");
                    let assoc_wql = format!(
                        "ASSOCIATORS OF {{MSFT_PhysicalDisk.ObjectId=\"{}\"}} WHERE AssocClass=MSFT_PhysicalDiskToStorageReliabilityCounter ResultClass=MSFT_StorageReliabilityCounter",
                        escaped_id
                    );
                    if let Ok(counters) =
                        conn.exec_query("root\\microsoft\\windows\\storage", &assoc_wql)
                    {
                        for counter in counters {
                            if let Some(t) = get_prop_f32(&counter, "Temperature") {
                                if t > 0.0 && t < 120.0 {
                                    temp_opt = Some(t);
                                    break;
                                }
                            }
                        }
                    }
                }

                if temp_opt.is_none() {
                    if let Some(&t) = direct_temps.get(&device_id) {
                        if t > 0.0 && t < 120.0 {
                            temp_opt = Some(t);
                        }
                    }
                }

                if let Some(temp) = temp_opt {
                    if is_valid_temperature(temp) {
                        sensors.push(TemperatureSensorInfo {
                            id: format!("storage_disk_{}", device_id),
                            name: name.clone(),
                            label: format!("{} ({})", name, bus_type),
                            temperature_celsius: temp,
                            sensor_type: "storage".to_string(),
                            provider: "StorageReliabilityCounter".to_string(),
                        });
                    }
                }
            }
        } else if conn
            .exec_query("root\\cimv2", "SELECT DeviceID FROM Win32_DiskDrive")
            .is_ok()
        {
            any_wmi_ok = true;
        }

        // 2. SATA/ATA SMART telemetry via root\wmi MSStorageDriver_ATAPISmartData
        if let Ok(smart_rows) = conn.exec_query(
            "root\\wmi",
            "SELECT InstanceName, VendorSpecific FROM MSStorageDriver_ATAPISmartData",
        ) {
            any_wmi_ok = true;
            for obj in smart_rows {
                let instance_name =
                    get_prop_string(&obj, "InstanceName").unwrap_or_else(|| "smart".to_string());
                if let Some(bytes) = get_prop_byte_array(&obj, "VendorSpecific") {
                    if let Some(temp) = parse_ata_smart_temperature(&bytes) {
                        let sanitized: String = instance_name
                            .chars()
                            .map(|c| {
                                if c.is_ascii_alphanumeric() || c == '_' {
                                    c
                                } else {
                                    '_'
                                }
                            })
                            .collect();
                        sensors.push(TemperatureSensorInfo {
                            id: format!("storage_smart_{}", sanitized),
                            name: "SATA SMART Drive".to_string(),
                            label: "SATA SMART Drive (SATA)".to_string(),
                            temperature_celsius: temp,
                            sensor_type: "storage".to_string(),
                            provider: "MSStorageDriver_ATAPISmartData".to_string(),
                        });
                    }
                }
            }
        }

        if any_wmi_ok {
            Ok(sensors)
        } else {
            Err(())
        }
    }

    pub fn query_all_acpi_thermal_zones_com() -> Option<Vec<TemperatureSensorInfo>> {
        let tx = get_wmi_worker()?;
        let (reply_tx, reply_rx) = mpsc::sync_channel(1);
        tx.send(WmiJob::AllThermalZones(reply_tx)).ok()?;
        reply_rx.recv().ok()?.ok()
    }

    pub fn query_acpi_wmi_sensors_com() -> Option<Vec<TemperatureSensorInfo>> {
        let tx = get_wmi_worker()?;
        let (reply_tx, reply_rx) = mpsc::sync_channel(1);
        tx.send(WmiJob::AcpiThermalOnly(reply_tx)).ok()?;
        reply_rx.recv().ok()?.ok()
    }

    pub fn query_perf_thermal_zone_sensors_com() -> Option<Vec<TemperatureSensorInfo>> {
        let tx = get_wmi_worker()?;
        let (reply_tx, reply_rx) = mpsc::sync_channel(1);
        tx.send(WmiJob::PerfThermalOnly(reply_tx)).ok()?;
        reply_rx.recv().ok()?.ok()
    }

    pub fn query_temperature_probe_sensors_com() -> Option<Vec<TemperatureSensorInfo>> {
        let tx = get_wmi_worker()?;
        let (reply_tx, reply_rx) = mpsc::sync_channel(1);
        tx.send(WmiJob::TempProbeOnly(reply_tx)).ok()?;
        reply_rx.recv().ok()?.ok()
    }

    pub fn query_physical_storage_sensors_com() -> Option<Vec<TemperatureSensorInfo>> {
        let tx = get_wmi_worker()?;
        let (reply_tx, reply_rx) = mpsc::sync_channel(1);
        tx.send(WmiJob::PhysicalStorage(reply_tx)).ok()?;
        reply_rx.recv().ok()?.ok()
    }
}

/// Maps `MSFT_PhysicalDisk.BusType` numeric codes to human-readable bus names.
pub fn decode_storage_bus_type(code: u16) -> &'static str {
    match code {
        0 => "Unknown",
        1 => "SCSI",
        2 => "ATAPI",
        3 => "ATA",
        4 => "1394",
        5 => "SSA",
        6 => "Fibre Channel",
        7 => "USB",
        8 => "RAID",
        9 => "iSCSI",
        10 => "SAS",
        11 => "SATA",
        12 => "SD",
        13 => "MMC",
        14 => "Virtual",
        15 => "File Backed Virtual",
        16 => "Storage Spaces",
        17 => "NVMe",
        18 => "SCM",
        _ => "Disk",
    }
}

/// Extracts drive temperature (°C) from raw `MSStorageDriver_ATAPISmartData.VendorSpecific` bytes.
pub fn parse_ata_smart_temperature(bytes: &[u8]) -> Option<f32> {
    if bytes.len() < 362 {
        return None;
    }
    let mut i = 2;
    while i < 362 && i + 5 < bytes.len() {
        let id = bytes[i];
        if id == 194 || id == 190 {
            let temp = bytes[i + 5] as f32;
            if is_valid_temperature(temp) {
                return Some(temp);
            }
        }
        i += 12;
    }
    None
}

/// Converts temperature in tenths of a Kelvin (deci-Kelvin, 0.1 K) to Celsius.
/// Formula: T_celsius = (deci_k - 2732.0) / 10.0
pub fn deci_kelvin_to_celsius(deci_k: f32) -> f32 {
    (deci_k - 2732.0) / 10.0
}

/// Converts temperature in Kelvin to Celsius.
/// Formula: T_celsius = k - 273.15
pub fn kelvin_to_celsius(k: f32) -> f32 {
    k - 273.15
}

/// Parses temperature values from `root\cimv2` `Win32_PerfFormattedData_Counters_ThermalZoneInformation`
/// which may be presented in deci-Kelvin, Kelvin, or raw Celsius.
pub fn parse_perf_thermal_zone_value(val: f32) -> Option<f32> {
    if (2000.0..=4000.0).contains(&val) {
        let c = deci_kelvin_to_celsius(val);
        if is_valid_temperature(c) {
            return Some(c);
        }
    } else if (200.0..=400.0).contains(&val) {
        let c = kelvin_to_celsius(val);
        if is_valid_temperature(c) {
            return Some(c);
        }
    } else if is_valid_temperature(val) {
        return Some(val);
    }
    None
}

/// Queries all ACPI thermal zones and probes via native Win32 COM WMI (`IWbemLocator` / `IWbemServices`),
/// falling back to consolidated PowerShell only if COM WMI is unavailable.
pub fn query_all_acpi_thermal_zones() -> Vec<TemperatureSensorInfo> {
    #[cfg(target_os = "windows")]
    {
        if let Some(sensors) = native_wmi::query_all_acpi_thermal_zones_com() {
            return sensors;
        }
        return query_all_acpi_thermal_zones_ps_fallback();
    }
    #[cfg(not(target_os = "windows"))]
    {
        Vec::new()
    }
}

#[cfg(target_os = "windows")]
fn query_all_acpi_thermal_zones_ps_fallback() -> Vec<TemperatureSensorInfo> {
        let mut cmd = std::process::Command::new("powershell.exe");
        use std::os::windows::process::CommandExt;
        cmd.creation_flags(0x08000000);
        cmd.args([
            "-NoProfile",
            "-NonInteractive",
            "-Command",
            "& { \
                $res = @{}; \
                $acpi = Get-CimInstance -Namespace root\\wmi -ClassName MSAcpi_ThermalZoneTemperature -ErrorAction SilentlyContinue | Select-Object InstanceName, CurrentTemperature; \
                if ($acpi) { $res.acpi = @($acpi) }; \
                $perf = Get-CimInstance -Namespace root\\cimv2 -ClassName Win32_PerfFormattedData_Counters_ThermalZoneInformation -ErrorAction SilentlyContinue | Select-Object Name, Temperature; \
                if ($perf) { $res.perf = @($perf) }; \
                $probe = Get-CimInstance -Namespace root\\cimv2 -ClassName Win32_TemperatureProbe -ErrorAction SilentlyContinue | Select-Object DeviceID, Name, CurrentReading; \
                if ($probe) { $res.probe = @($probe) }; \
                $res | ConvertTo-Json -Compress \
            }",
        ]);
        let output = super::run_command_with_timeout(cmd, std::time::Duration::from_secs(2));

        if let Some(json_str) = output {
            let mut sensors = Vec::new();
            let trimmed = json_str.trim();
            if !trimmed.is_empty() {
                if let Ok(value) = serde_json::from_str::<serde_json::Value>(trimmed) {
                    if let Some(acpi_items) = value.get("acpi").and_then(|v| v.as_array()) {
                        for (idx, item) in acpi_items.iter().enumerate() {
                            let instance_name = item.get("InstanceName").and_then(|v| v.as_str()).unwrap_or("ThermalZone");
                            if let Some(raw_deci_k) = item.get("CurrentTemperature").and_then(|v| v.as_f64()).map(|v| v as f32) {
                                if (2000.0..=4000.0).contains(&raw_deci_k) {
                                    let celsius = deci_kelvin_to_celsius(raw_deci_k);
                                    if is_valid_temperature(celsius) {
                                        sensors.push(TemperatureSensorInfo {
                                            id: format!("acpi_thermal_zone_{}", idx),
                                            name: format!("ACPI Thermal Zone {}", idx),
                                            label: format!("{} ({:.1}°C)", instance_name, celsius),
                                            temperature_celsius: celsius,
                                            sensor_type: "cpu".to_string(),
                                            provider: "ACPI Thermal Zone".to_string(),
                                        });
                                    }
                                }
                            }
                        }
                    }

                    if let Some(perf_items) = value.get("perf").and_then(|v| v.as_array()) {
                        for (idx, item) in perf_items.iter().enumerate() {
                            let raw_name = item.get("Name").and_then(|v| v.as_str()).unwrap_or("ThermalZone");
                            let clean_name = raw_name
                                .trim_start_matches("\\Thermal Zone Information(")
                                .trim_end_matches(")\\Temperature")
                                .replace(['\\', '/', '(', ')', '"'], "");

                            if let Some(raw_temp) = item.get("Temperature").and_then(|v| v.as_f64()).map(|v| v as f32) {
                                if let Some(celsius) = parse_perf_thermal_zone_value(raw_temp) {
                                    sensors.push(TemperatureSensorInfo {
                                        id: format!("perf_thermal_zone_{}", idx),
                                        name: format!("Thermal Zone {}", clean_name),
                                        label: format!("ACPI PerfZone - {} ({:.1}°C)", clean_name, celsius),
                                        temperature_celsius: celsius,
                                        sensor_type: "cpu".to_string(),
                                        provider: "Thermal Zone (root\\cimv2)".to_string(),
                                    });
                                }
                            }
                        }
                    }

                    if let Some(probe_items) = value.get("probe").and_then(|v| v.as_array()) {
                        for (idx, item) in probe_items.iter().enumerate() {
                            let device_id = item.get("DeviceID").and_then(|v| v.as_str()).unwrap_or("");
                            let name = item.get("Name").and_then(|v| v.as_str()).unwrap_or("Temperature Probe");
                            if let Some(reading) = item.get("CurrentReading").and_then(|v| v.as_f64()).map(|v| v as f32) {
                                let temp_c = if (2000.0..=4000.0).contains(&reading) {
                                    deci_kelvin_to_celsius(reading)
                                } else if (200.0..=400.0).contains(&reading) {
                                    kelvin_to_celsius(reading)
                                } else if (100.0..=1200.0).contains(&reading) {
                                    reading / 10.0
                                } else {
                                    reading
                                };

                                if is_valid_temperature(temp_c) {
                                    sensors.push(TemperatureSensorInfo {
                                        id: format!("wmi_probe_{}", idx),
                                        name: name.to_string(),
                                        label: format!("{} ({:.1}°C)", name, temp_c),
                                        temperature_celsius: temp_c,
                                        sensor_type: classify_sensor(device_id, name, ""),
                                        provider: "Win32_TemperatureProbe".to_string(),
                                    });
                                }
                            }
                        }
                    }
                }
            }
            return sensors;
        }
    Vec::new()
}

/// Queries temperature sensors for all physical storage drives (NVMe / SSD / SATA)
/// via native Win32 COM WMI (`MSFT_PhysicalDisk` / `MSFT_StorageReliabilityCounter` / `MSStorageDriver_ATAPISmartData`),
/// falling back to PowerShell only if COM WMI is unavailable. Never emits mock temperatures.
pub fn query_physical_storage_sensors() -> Vec<TemperatureSensorInfo> {
    #[cfg(target_os = "windows")]
    {
        if let Some(sensors) = native_wmi::query_physical_storage_sensors_com() {
            return sensors;
        }
        query_physical_storage_sensors_ps_fallback()
    }
    #[cfg(not(target_os = "windows"))]
    {
        Vec::new()
    }
}

#[cfg(target_os = "windows")]
fn query_physical_storage_sensors_ps_fallback() -> Vec<TemperatureSensorInfo> {
        let mut cmd = std::process::Command::new("powershell.exe");
        use std::os::windows::process::CommandExt;
        cmd.creation_flags(0x08000000);
        cmd.args([
            "-NoProfile",
            "-NonInteractive",
            "-Command",
            "& { \
                $drives = @(); \
                $disks = Get-PhysicalDisk -ErrorAction SilentlyContinue; \
                if ($disks) { \
                    foreach ($d in $disks) { \
                        $r = $null; \
                        try { $r = $d | Get-StorageReliabilityCounter -ErrorAction SilentlyContinue } catch {}; \
                        if ($r -and $r.Temperature -gt 0 -and $r.Temperature -lt 120) { \
                            $drives += [PSCustomObject]@{ \
                                Id = 'disk_' + $d.DeviceId; \
                                Name = [string]$d.FriendlyName; \
                                BusType = [string]$d.BusType; \
                                Temp = [double]$r.Temperature; \
                                Provider = 'StorageReliabilityCounter' \
                            } \
                        } \
                    } \
                }; \
                $smart = Get-CimInstance -Namespace root\\wmi -ClassName MSStorageDriver_ATAPISmartData -ErrorAction SilentlyContinue; \
                if ($smart) { \
                    foreach ($s in $smart) { \
                        $bytes = $s.VendorSpecific; \
                        if ($bytes -and $bytes.Length -ge 362) { \
                            for ($i = 2; $i -lt 362; $i += 12) { \
                                $id = $bytes[$i]; \
                                if ($id -eq 194 -or $id -eq 190) { \
                                    $temp = $bytes[$i + 5]; \
                                    if ($temp -gt 5 -and $temp -lt 118) { \
                                        $drives += [PSCustomObject]@{ \
                                            Id = 'smart_' + ($s.InstanceName -replace '[^a-zA-Z0-9_]','_'); \
                                            Name = 'SATA SMART Drive'; \
                                            BusType = 'SATA'; \
                                            Temp = [double]$temp; \
                                            Provider = 'MSStorageDriver_ATAPISmartData' \
                                        }; \
                                        break \
                                    } \
                                } \
                            } \
                        } \
                    } \
                }; \
                $drives | ConvertTo-Json -Compress \
            }",
        ]);
        let output = super::run_command_with_timeout(cmd, std::time::Duration::from_secs(2));

        if let Some(json_str) = output {
            let mut sensors = Vec::new();
            let trimmed = json_str.trim();
            if !trimmed.is_empty() {
                if let Ok(value) = serde_json::from_str::<serde_json::Value>(trimmed) {
                    let items = match value {
                        serde_json::Value::Array(arr) => arr,
                        serde_json::Value::Object(_) => vec![value],
                        _ => vec![],
                    };

                    for item in items {
                        let id_raw = item.get("Id").and_then(|v| v.as_str()).unwrap_or("disk_0");
                        let name = item.get("Name").and_then(|v| v.as_str()).unwrap_or("Storage Drive");
                        let bus_type = item.get("BusType").and_then(|v| v.as_str()).unwrap_or("Disk");
                        let provider = item.get("Provider").and_then(|v| v.as_str()).unwrap_or("Storage Reliability");

                        if let Some(temp) = item.get("Temp").and_then(|v| v.as_f64()).map(|v| v as f32) {
                            if is_valid_temperature(temp) {
                                sensors.push(TemperatureSensorInfo {
                                    id: format!("storage_{}", id_raw),
                                    name: name.to_string(),
                                    label: format!("{} ({})", name, bus_type),
                                    temperature_celsius: temp,
                                    sensor_type: "storage".to_string(),
                                    provider: provider.to_string(),
                                });
                            }
                        }
                    }
                }
            }
            return sensors;
        }
    Vec::new()
}

/// Queries `MSAcpi_ThermalZoneTemperature` from `root\wmi`.
pub fn query_acpi_wmi_sensors() -> Vec<TemperatureSensorInfo> {
    #[cfg(target_os = "windows")]
    {
        if let Some(sensors) = native_wmi::query_acpi_wmi_sensors_com() {
            return sensors;
        }
        query_acpi_wmi_sensors_ps_fallback()
    }
    #[cfg(not(target_os = "windows"))]
    {
        Vec::new()
    }
}

#[cfg(target_os = "windows")]
fn query_acpi_wmi_sensors_ps_fallback() -> Vec<TemperatureSensorInfo> {
        let mut cmd = std::process::Command::new("powershell.exe");
        use std::os::windows::process::CommandExt;
        cmd.creation_flags(0x08000000);
        cmd.args([
            "-NoProfile",
            "-NonInteractive",
            "-Command",
            "Get-CimInstance -Namespace root\\wmi -ClassName MSAcpi_ThermalZoneTemperature -ErrorAction SilentlyContinue | Select-Object InstanceName, CurrentTemperature | ConvertTo-Json -Compress",
        ]);
        let output = super::run_command_with_timeout(cmd, std::time::Duration::from_secs(2));

        if let Some(json_str) = output {
            let mut sensors = Vec::new();
            let trimmed = json_str.trim();
            if !trimmed.is_empty() {
                if let Ok(value) = serde_json::from_str::<serde_json::Value>(trimmed) {
                    let items = match value {
                        serde_json::Value::Array(arr) => arr,
                        serde_json::Value::Object(_) => vec![value],
                        _ => vec![],
                    };

                    for (idx, item) in items.iter().enumerate() {
                        let instance_name = item.get("InstanceName").and_then(|v| v.as_str()).unwrap_or("ThermalZone");
                        if let Some(raw_deci_k) = item.get("CurrentTemperature").and_then(|v| v.as_f64()).map(|v| v as f32) {
                            if (2000.0..=4000.0).contains(&raw_deci_k) {
                                let celsius = deci_kelvin_to_celsius(raw_deci_k);
                                if is_valid_temperature(celsius) {
                                    sensors.push(TemperatureSensorInfo {
                                        id: format!("acpi_thermal_zone_{}", idx),
                                        name: format!("ACPI Thermal Zone {}", idx),
                                        label: format!("{} ({:.1}°C)", instance_name, celsius),
                                        temperature_celsius: celsius,
                                        sensor_type: "cpu".to_string(),
                                        provider: "ACPI Thermal Zone".to_string(),
                                    });
                                }
                            }
                        }
                    }
                }
            }
            return sensors;
        }
    Vec::new()
}

/// Queries `Win32_PerfFormattedData_Counters_ThermalZoneInformation` from `root\cimv2`.
/// This provides laptop thermal zone data on systems where `root\wmi` is restricted.
pub fn query_perf_thermal_zone_sensors() -> Vec<TemperatureSensorInfo> {
    #[cfg(target_os = "windows")]
    {
        if let Some(sensors) = native_wmi::query_perf_thermal_zone_sensors_com() {
            return sensors;
        }
        query_perf_thermal_zone_sensors_ps_fallback()
    }
    #[cfg(not(target_os = "windows"))]
    {
        Vec::new()
    }
}

#[cfg(target_os = "windows")]
fn query_perf_thermal_zone_sensors_ps_fallback() -> Vec<TemperatureSensorInfo> {
        let mut cmd = std::process::Command::new("powershell.exe");
        use std::os::windows::process::CommandExt;
        cmd.creation_flags(0x08000000);
        cmd.args([
            "-NoProfile",
            "-NonInteractive",
            "-Command",
            "Get-CimInstance -Namespace root\\cimv2 -ClassName Win32_PerfFormattedData_Counters_ThermalZoneInformation -ErrorAction SilentlyContinue | Select-Object Name, Temperature | ConvertTo-Json -Compress",
        ]);
        let output = super::run_command_with_timeout(cmd, std::time::Duration::from_secs(2));

        if let Some(json_str) = output {
            let mut sensors = Vec::new();
            let trimmed = json_str.trim();
            if !trimmed.is_empty() {
                if let Ok(value) = serde_json::from_str::<serde_json::Value>(trimmed) {
                    let items = match value {
                        serde_json::Value::Array(arr) => arr,
                        serde_json::Value::Object(_) => vec![value],
                        _ => vec![],
                    };

                    for (idx, item) in items.iter().enumerate() {
                        let raw_name = item.get("Name").and_then(|v| v.as_str()).unwrap_or("ThermalZone");
                        let clean_name = raw_name
                            .trim_start_matches("\\Thermal Zone Information(")
                            .trim_end_matches(")\\Temperature")
                            .replace(['\\', '/', '(', ')', '"'], "");

                        if let Some(raw_temp) = item.get("Temperature").and_then(|v| v.as_f64()).map(|v| v as f32) {
                            if let Some(celsius) = parse_perf_thermal_zone_value(raw_temp) {
                                sensors.push(TemperatureSensorInfo {
                                    id: format!("perf_thermal_zone_{}", idx),
                                    name: format!("Thermal Zone {}", clean_name),
                                    label: format!("ACPI PerfZone - {} ({:.1}°C)", clean_name, celsius),
                                    temperature_celsius: celsius,
                                    sensor_type: "cpu".to_string(),
                                    provider: "Thermal Zone (root\\cimv2)".to_string(),
                                });
                            }
                        }
                    }
                }
            }
            return sensors;
        }
    Vec::new()
}

/// Queries `Win32_TemperatureProbe` from `root\cimv2` (supported on workstation & enterprise motherboards).
pub fn query_temperature_probe_sensors() -> Vec<TemperatureSensorInfo> {
    #[cfg(target_os = "windows")]
    {
        if let Some(sensors) = native_wmi::query_temperature_probe_sensors_com() {
            return sensors;
        }
        query_temperature_probe_sensors_ps_fallback()
    }
    #[cfg(not(target_os = "windows"))]
    {
        Vec::new()
    }
}

#[cfg(target_os = "windows")]
fn query_temperature_probe_sensors_ps_fallback() -> Vec<TemperatureSensorInfo> {
        let mut cmd = std::process::Command::new("powershell.exe");
        use std::os::windows::process::CommandExt;
        cmd.creation_flags(0x08000000);
        cmd.args([
            "-NoProfile",
            "-NonInteractive",
            "-Command",
            "Get-CimInstance -Namespace root\\cimv2 -ClassName Win32_TemperatureProbe -ErrorAction SilentlyContinue | Select-Object DeviceID, Name, CurrentReading | ConvertTo-Json -Compress",
        ]);
        let output = super::run_command_with_timeout(cmd, std::time::Duration::from_secs(2));

        if let Some(json_str) = output {
            let mut sensors = Vec::new();
            let trimmed = json_str.trim();
            if !trimmed.is_empty() {
                if let Ok(value) = serde_json::from_str::<serde_json::Value>(trimmed) {
                    let items = match value {
                        serde_json::Value::Array(arr) => arr,
                        serde_json::Value::Object(_) => vec![value],
                        _ => vec![],
                    };

                    for (idx, item) in items.iter().enumerate() {
                        let device_id = item.get("DeviceID").and_then(|v| v.as_str()).unwrap_or("");
                        let name = item.get("Name").and_then(|v| v.as_str()).unwrap_or("Temperature Probe");
                        if let Some(reading) = item.get("CurrentReading").and_then(|v| v.as_f64()).map(|v| v as f32) {
                            let temp_c = if (2000.0..=4000.0).contains(&reading) {
                                deci_kelvin_to_celsius(reading)
                            } else if (200.0..=400.0).contains(&reading) {
                                kelvin_to_celsius(reading)
                            } else if (100.0..=1200.0).contains(&reading) {
                                reading / 10.0
                            } else {
                                reading
                            };

                            if is_valid_temperature(temp_c) {
                                sensors.push(TemperatureSensorInfo {
                                    id: format!("wmi_probe_{}", idx),
                                    name: name.to_string(),
                                    label: format!("{} ({:.1}°C)", name, temp_c),
                                    temperature_celsius: temp_c,
                                    sensor_type: classify_sensor(device_id, name, ""),
                                    provider: "Win32_TemperatureProbe".to_string(),
                                });
                            }
                        }
                    }
                }
            }
            return sensors;
        }
    Vec::new()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_deci_kelvin_to_celsius_conversions() {
        assert_eq!(deci_kelvin_to_celsius(2732.0), 0.0);
        assert!((deci_kelvin_to_celsius(3000.0) - 26.8).abs() < 0.01);
        assert_eq!(deci_kelvin_to_celsius(3232.0), 50.0);
        assert_eq!(deci_kelvin_to_celsius(3432.0), 70.0);
        assert_eq!(deci_kelvin_to_celsius(3732.0), 100.0);
    }

    #[test]
    fn test_kelvin_to_celsius_conversions() {
        assert!((kelvin_to_celsius(273.15) - 0.0).abs() < 0.01);
        assert!((kelvin_to_celsius(300.0) - 26.85).abs() < 0.01);
        assert!((kelvin_to_celsius(323.15) - 50.0).abs() < 0.01);
        assert!((kelvin_to_celsius(343.15) - 70.0).abs() < 0.01);
    }

    #[test]
    fn test_parse_perf_thermal_zone_value() {
        // Deci-Kelvin format
        let val_dk = parse_perf_thermal_zone_value(3250.0);
        assert!(val_dk.is_some());
        assert!((val_dk.unwrap() - 51.8).abs() < 0.01);

        // Kelvin format
        let val_k = parse_perf_thermal_zone_value(320.0);
        assert!(val_k.is_some());
        assert!((val_k.unwrap() - 46.85).abs() < 0.01);

        // Direct Celsius format
        let val_c = parse_perf_thermal_zone_value(48.5);
        assert_eq!(val_c, Some(48.5));

        // Invalid bounds
        assert_eq!(parse_perf_thermal_zone_value(0.0), None);
        assert_eq!(parse_perf_thermal_zone_value(5000.0), None);
    }

    #[test]
    fn test_decode_storage_bus_type() {
        assert_eq!(decode_storage_bus_type(11), "SATA");
        assert_eq!(decode_storage_bus_type(17), "NVMe");
        assert_eq!(decode_storage_bus_type(7), "USB");
        assert_eq!(decode_storage_bus_type(8), "RAID");
        assert_eq!(decode_storage_bus_type(999), "Disk");
    }

    #[test]
    fn test_parse_ata_smart_temperature() {
        assert_eq!(parse_ata_smart_temperature(&[0u8; 100]), None);

        let mut buf = vec![0u8; 362];
        // Attribute 194 (temperature) at offset 2, current value byte at +5
        buf[2] = 194;
        buf[7] = 42;
        assert_eq!(parse_ata_smart_temperature(&buf), Some(42.0));

        // Out-of-range temperature should be rejected (Zero-Mock / valid physical bounds)
        buf[7] = 200;
        assert_eq!(parse_ata_smart_temperature(&buf), None);
    }

    #[cfg(target_os = "windows")]
    #[test]
    fn test_com_guard_handles_reinit_gracefully() {
        let g1 = native_wmi::ComGuard::init();
        assert!(g1.is_ok());
        let g2 = native_wmi::ComGuard::init();
        assert!(g2.is_ok());
    }

    #[cfg(target_os = "windows")]
    #[test]
    fn test_native_wmi_thermal_and_storage_smoke() {
        let thermal = query_all_acpi_thermal_zones();
        for s in &thermal {
            assert!(is_valid_temperature(s.temperature_celsius));
        }
        let storage = query_physical_storage_sensors();
        for s in &storage {
            assert!(is_valid_temperature(s.temperature_celsius));
        }
    }
}
