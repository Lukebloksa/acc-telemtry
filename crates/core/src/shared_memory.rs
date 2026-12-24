//! Sdílená paměť ACC. Pořadí polí a zdroje popisuje `docs/sdilena-pamet.md`.
//!
//! Pole se nesmí přehazovat ani vynechávat, pozice každého závisí na všech před ním.

use crate::frame::{Conditions, Frame, Sample};

pub const PHYSICS_MAP: &str = "Local\\acpmf_physics";
pub const GRAPHICS_MAP: &str = "Local\\acpmf_graphics";
pub const STATIC_MAP: &str = "Local\\acpmf_static";

const MAX_CARS: usize = 60;

/// Struktura složená jen z čísel, ve které je platná každá kombinace bajtů.
///
/// # Safety
/// Implementovat jen pro `repr(C)` struktury z celých a desetinných čísel.
pub unsafe trait Page: Copy {
    fn zeroed() -> Self {
        // SAFETY: podle podmínky traitu jsou samé nuly platná hodnota.
        unsafe { std::mem::zeroed() }
    }
}

unsafe impl Page for PhysicsPage {}
unsafe impl Page for GraphicsPage {}
unsafe impl Page for StaticPage {}

#[repr(C)]
#[derive(Clone, Copy)]
pub struct PhysicsPage {
    pub packet_id: i32,
    pub gas: f32,
    pub brake: f32,
    pub fuel: f32,
    /// 0 = zpátečka, 1 = neutrál, 2 = první.
    pub gear: i32,
    pub rpms: i32,
    pub steer_angle: f32,
    pub speed_kmh: f32,
    pub velocity: [f32; 3],
    pub acc_g: [f32; 3],
    pub wheel_slip: [f32; 4],
    pub wheel_load: [f32; 4],
    pub wheels_pressure: [f32; 4],
    pub wheel_angular_speed: [f32; 4],
    pub tyre_wear: [f32; 4],
    pub tyre_dirty_level: [f32; 4],
    pub tyre_core_temperature: [f32; 4],
    pub camber_rad: [f32; 4],
    pub suspension_travel: [f32; 4],
    pub drs: f32,
    pub tc: f32,
    pub heading: f32,
    pub pitch: f32,
    pub roll: f32,
    pub cg_height: f32,
    pub car_damage: [f32; 5],
    pub number_of_tyres_out: i32,
    pub pit_limiter_on: i32,
    pub abs: f32,
    pub kers_charge: f32,
    pub kers_input: f32,
    pub auto_shifter_on: i32,
    pub ride_height: [f32; 2],
    pub turbo_boost: f32,
    pub ballast: f32,
    pub air_density: f32,
    pub air_temp: f32,
    pub road_temp: f32,
    pub local_angular_vel: [f32; 3],
    pub final_ff: f32,
    pub performance_meter: f32,
    pub engine_brake: i32,
    pub ers_recovery_level: i32,
    pub ers_power_level: i32,
    pub ers_heat_charging: i32,
    pub ers_is_charging: i32,
    pub kers_current_kj: f32,
    pub drs_available: i32,
    pub drs_enabled: i32,
    pub brake_temp: [f32; 4],
    pub clutch: f32,
    pub tyre_temp_i: [f32; 4],
    pub tyre_temp_m: [f32; 4],
    pub tyre_temp_o: [f32; 4],
    pub is_ai_controlled: i32,
    pub tyre_contact_point: [[f32; 3]; 4],
    pub tyre_contact_normal: [[f32; 3]; 4],
    pub tyre_contact_heading: [[f32; 3]; 4],
    pub brake_bias: f32,
    pub local_velocity: [f32; 3],
    pub p2p_activations: i32,
    pub p2p_status: i32,
    pub current_max_rpm: i32,
    pub mz: [f32; 4],
    pub fx: [f32; 4],
    pub fy: [f32; 4],
    pub slip_ratio: [f32; 4],
    pub slip_angle: [f32; 4],
    pub tc_in_action: i32,
    pub abs_in_action: i32,
    // Další pole (poškození, destičky, vibrace) nepotřebujeme, proto tady čtení končí.
}

#[repr(C)]
#[derive(Clone, Copy)]
pub struct GraphicsPage {
    pub packet_id: i32,
    pub status: i32,
    pub session: i32,
    pub current_time: [u16; 15],
    pub last_time: [u16; 15],
    pub best_time: [u16; 15],
    pub split: [u16; 15],
    pub completed_laps: i32,
    pub position: i32,
    pub i_current_time: i32,
    pub i_last_time: i32,
    pub i_best_time: i32,
    pub session_time_left: f32,
    pub distance_traveled: f32,
    pub is_in_pit: i32,
    pub current_sector_index: i32,
    pub last_sector_time: i32,
    pub number_of_laps: i32,
    pub tyre_compound: [u16; 33],
    pub replay_time_multiplier: f32,
    pub normalized_car_position: f32,
    pub active_cars: i32,
    pub car_coordinates: [[f32; 3]; MAX_CARS],
    pub car_id: [i32; MAX_CARS],
    pub player_car_id: i32,
    pub penalty_time: f32,
    pub flag: i32,
    pub penalty: i32,
    pub ideal_line_on: i32,
    pub is_in_pit_lane: i32,
    pub surface_grip: f32,
    pub mandatory_pit_done: i32,
    pub wind_speed: f32,
    pub wind_direction: f32,
    pub is_setup_menu_visible: i32,
    pub main_display_index: i32,
    pub secondary_display_index: i32,
    pub tc_level: i32,
    pub tc_cut_level: i32,
    pub engine_map: i32,
    pub abs_level: i32,
    pub fuel_x_lap: f32,
    pub rain_lights: i32,
    pub flashing_lights: i32,
    pub lights_stage: i32,
    pub exhaust_temperature: f32,
    pub wiper_level: i32,
    pub driver_stint_total_time_left: i32,
    pub driver_stint_time_left: i32,
    pub rain_tyres: i32,
    pub session_index: i32,
    pub used_fuel: f32,
    pub delta_lap_time: [u16; 15],
    pub i_delta_lap_time: i32,
    pub estimated_lap_time: [u16; 15],
    pub i_estimated_lap_time: i32,
    pub is_delta_positive: i32,
    pub i_split: i32,
    pub is_valid_lap: i32,
    pub fuel_estimated_laps: f32,
    pub track_status: [u16; 33],
    // O kousek dál se zdroje rozcházejí (GlobalWhite), proto tady čtení končí.
}

#[repr(C)]
#[derive(Clone, Copy)]
pub struct StaticPage {
    pub sm_version: [u16; 15],
    pub ac_version: [u16; 15],
    pub number_of_sessions: i32,
    pub num_cars: i32,
    pub car_model: [u16; 33],
    pub track: [u16; 33],
    // Jméno hráče ani nic dalšího nečteme.
}

fn text(chars: &[u16]) -> String {
    let end = chars.iter().position(|&c| c == 0).unwrap_or(chars.len());
    String::from_utf16_lossy(&chars[..end])
}

pub fn conditions(p: &PhysicsPage, g: &GraphicsPage, s: &StaticPage) -> Conditions {
    Conditions {
        car: text(&s.car_model),
        track: text(&s.track),
        game_version: text(&s.ac_version),
        shared_memory_version: text(&s.sm_version),
        track_status: text(&g.track_status),
        air_temperature: p.air_temp,
        road_temperature: p.road_temp,
        rain_tyres: g.rain_tyres != 0,
    }
}

pub fn frame(time: f64, p: &PhysicsPage, g: &GraphicsPage, conditions: std::sync::Arc<Conditions>) -> Frame {
    let cars = g.active_cars.clamp(0, MAX_CARS as i32) as usize;
    let [x, y, z] =
        g.car_id[..cars].iter().position(|&id| id == g.player_car_id).map_or([0.0; 3], |i| g.car_coordinates[i]);

    Frame {
        time,
        status: g.status.into(),
        session: g.session,
        session_index: g.session_index,
        completed_laps: g.completed_laps,
        last_lap_ms: g.i_last_time,
        conditions,
        sample: Sample {
            lap_time_ms: g.i_current_time,
            is_valid_lap: g.is_valid_lap != 0,
            in_pits: g.is_in_pit != 0 || g.is_in_pit_lane != 0,
            position: g.normalized_car_position,
            x,
            y,
            z,
            speed_kmh: p.speed_kmh,
            gas: p.gas,
            brake: p.brake,
            clutch: p.clutch,
            steer: p.steer_angle,
            gear: p.gear - 1,
            rpm: p.rpms,
            acceleration: p.acc_g,
            tc: p.tc,
            abs: p.abs,
            tc_in_action: p.tc_in_action,
            abs_in_action: p.abs_in_action,
            fuel: p.fuel,
            tyre_pressure: p.wheels_pressure,
            tyre_temperature: p.tyre_core_temperature,
            brake_temperature: p.brake_temp,
        },
    }
}

#[cfg(windows)]
pub use windows::AccSource;

#[cfg(windows)]
mod windows {
    use std::{
        io,
        marker::PhantomData,
        ptr,
        sync::Arc,
        time::{Duration, Instant},
    };

    use windows_sys::Win32::{
        Foundation::{CloseHandle, ERROR_FILE_NOT_FOUND, HANDLE},
        System::Memory::{FILE_MAP_READ, MEMORY_MAPPED_VIEW_ADDRESS, MapViewOfFile, OpenFileMappingW, UnmapViewOfFile},
    };

    use super::*;
    use crate::source::TelemetrySource;

    const READ_INTERVAL: Duration = Duration::from_millis(16);
    const SEARCH_INTERVAL: Duration = Duration::from_secs(2);
    const STALE_AFTER: Duration = Duration::from_secs(5);

    /// Čte živá data ze hry. Paměť otevírá jen pro čtení, takže do hry zapsat ani nemůže.
    pub struct AccSource {
        started: Instant,
        maps: Option<Maps>,
        last_packets: (i32, i32),
        last_change: Instant,
        conditions: Arc<Conditions>,
    }

    struct Maps {
        physics: View<PhysicsPage>,
        graphics: View<GraphicsPage>,
        statics: View<StaticPage>,
    }

    impl Default for AccSource {
        fn default() -> Self {
            let now = Instant::now();
            Self { started: now, maps: None, last_packets: (-1, -1), last_change: now, conditions: Arc::default() }
        }
    }

    impl AccSource {
        fn open(&mut self) -> io::Result<()> {
            self.maps = match Maps::open() {
                Ok(maps) => Some(maps),
                Err(e) if e.raw_os_error() == Some(ERROR_FILE_NOT_FOUND as i32) => None,
                Err(e) => return Err(e),
            };
            self.last_change = Instant::now();
            Ok(())
        }
    }

    impl TelemetrySource for AccSource {
        fn read(&mut self) -> io::Result<Option<Frame>> {
            if self.maps.is_none() {
                self.open()?;
            }
            let Some(maps) = &self.maps else { return Ok(None) };

            // Hra může zapisovat právě teď. Když se číslo paketu během čtení změní, čteme znovu.
            let mut physics = maps.physics.read();
            for _ in 0..3 {
                let again = maps.physics.read();
                let same = again.packet_id == physics.packet_id;
                physics = again;
                if same {
                    break;
                }
            }
            let graphics = maps.graphics.read();

            let packets = (physics.packet_id, graphics.packet_id);
            if packets == self.last_packets {
                // Windows drží paměť, dokud ji máme otevřenou, i když hra už skončila.
                // Po chvíli ticha ji proto pustíme a zkusíme najít znovu.
                if self.last_change.elapsed() > STALE_AFTER {
                    self.maps = None;
                    self.open()?;
                }
                return Ok(None);
            }
            self.last_packets = packets;
            self.last_change = Instant::now();

            let conditions = conditions(&physics, &graphics, &maps.statics.read());
            if *self.conditions != conditions {
                self.conditions = Arc::new(conditions);
            }
            let time = self.started.elapsed().as_secs_f64();
            Ok(Some(frame(time, &physics, &graphics, self.conditions.clone())))
        }

        fn is_connected(&self) -> bool {
            self.maps.is_some()
        }

        fn interval(&self) -> Duration {
            if self.maps.is_some() { READ_INTERVAL } else { SEARCH_INTERVAL }
        }
    }

    impl Maps {
        fn open() -> io::Result<Self> {
            Ok(Self {
                physics: View::open(PHYSICS_MAP)?,
                graphics: View::open(GRAPHICS_MAP)?,
                statics: View::open(STATIC_MAP)?,
            })
        }
    }

    struct View<T> {
        handle: HANDLE,
        address: MEMORY_MAPPED_VIEW_ADDRESS,
        page: PhantomData<T>,
    }

    // SAFETY: paměť jen čteme a uvolňuje ji jediný vlastník, na vlákně nezáleží.
    unsafe impl<T> Send for View<T> {}

    impl<T: Page> View<T> {
        fn open(name: &str) -> io::Result<Self> {
            let name: Vec<u16> = name.encode_utf16().chain([0]).collect();
            // SAFETY: jméno je ukončené nulou a žije po celé volání. Velikost zadáváme přesně,
            // takže když je paměť menší než naše struktura, Windows ji odmítne otevřít.
            unsafe {
                let handle = OpenFileMappingW(FILE_MAP_READ, 0, name.as_ptr());
                if handle.is_null() {
                    return Err(io::Error::last_os_error());
                }
                let address = MapViewOfFile(handle, FILE_MAP_READ, 0, 0, size_of::<T>());
                if address.Value.is_null() {
                    let error = io::Error::last_os_error();
                    CloseHandle(handle);
                    return Err(error);
                }
                Ok(Self { handle, address, page: PhantomData })
            }
        }

        fn read(&self) -> T {
            // SAFETY: adresa je zarovnaná na stránku a mapuje aspoň size_of::<T>() bajtů.
            // Page zaručuje, že je platná každá kombinace bajtů. Hra zapisuje souběžně, proto volatile.
            unsafe { ptr::read_volatile(self.address.Value.cast::<T>()) }
        }
    }

    impl<T> Drop for View<T> {
        fn drop(&mut self) {
            // SAFETY: obojí jsme otevřeli v open() a uvolňujeme jednou.
            unsafe {
                UnmapViewOfFile(self.address);
                CloseHandle(self.handle);
            }
        }
    }

    #[cfg(test)]
    mod tests {
        use windows_sys::Win32::{
            Foundation::INVALID_HANDLE_VALUE,
            System::Memory::{CreateFileMappingW, FILE_MAP_WRITE, PAGE_READWRITE},
        };

        use super::*;

        /// Vytvoří sdílenou paměť stejně jako hra a nechá ji otevřenou do konce testu.
        fn publish<T: Page>(name: &str, page: T) -> *mut T {
            let name: Vec<u16> = name.encode_utf16().chain([0]).collect();
            unsafe {
                let handle =
                    CreateFileMappingW(INVALID_HANDLE_VALUE, ptr::null(), PAGE_READWRITE, 0, 4096, name.as_ptr());
                assert!(!handle.is_null());
                let address = MapViewOfFile(handle, FILE_MAP_WRITE, 0, 0, 0).Value.cast::<T>();
                assert!(!address.is_null());
                address.write_volatile(page);
                address
            }
        }

        #[test]
        fn reads_what_the_game_publishes() {
            let mut source = AccSource::default();
            assert!(source.read().unwrap().is_none());
            assert!(!source.is_connected());

            let (p, g, s) = crate::shared_memory::tests::pages();
            publish(STATIC_MAP, s);
            publish(GRAPHICS_MAP, g);
            let physics = publish(PHYSICS_MAP, p);

            let frame = source.read().unwrap().expect("nový snímek");
            assert_eq!(frame.conditions.track, "Spa");
            assert_eq!(frame.sample.speed_kmh, 211.5);
            assert!(source.read().unwrap().is_none(), "stejný paket se nesmí vrátit dvakrát");

            unsafe { (*physics).packet_id += 1 };
            assert!(source.read().unwrap().is_some());
        }
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use std::{mem::offset_of, sync::Arc};

    use super::*;
    use crate::frame::GameStatus;

    fn wide<const N: usize>(value: &str) -> [u16; N] {
        let mut out = [0; N];
        for (to, from) in out.iter_mut().zip(value.encode_utf16()) {
            *to = from;
        }
        out
    }

    pub fn pages() -> (PhysicsPage, GraphicsPage, StaticPage) {
        let mut p = PhysicsPage::zeroed();
        p.packet_id = 7;
        p.gear = 5;
        p.speed_kmh = 211.5;
        p.wheels_pressure = [26.1, 26.2, 26.3, 26.4];
        let mut g = GraphicsPage::zeroed();
        g.packet_id = 3;
        g.status = 2;
        g.active_cars = 2;
        g.car_id[..2].copy_from_slice(&[1001, 1002]);
        g.player_car_id = 1002;
        g.car_coordinates[1] = [10.0, 20.0, 30.0];
        g.is_valid_lap = 1;
        g.is_in_pit_lane = 1;
        g.track_status = wide("OPTIMUM");
        let mut s = StaticPage::zeroed();
        s.car_model = wide("mercedes_amg_gt3");
        s.track = wide("Spa");
        (p, g, s)
    }

    /// Bajtové pozice spočítané ručně z popisu struktury, ať přehozené pole neprojde bez povšimnutí.
    #[test]
    fn fields_sit_at_documented_offsets() {
        assert_eq!(offset_of!(PhysicsPage, wheels_pressure), 88);
        assert_eq!(offset_of!(PhysicsPage, tyre_core_temperature), 152);
        assert_eq!(offset_of!(PhysicsPage, tc), 204);
        assert_eq!(offset_of!(PhysicsPage, abs), 252);
        assert_eq!(offset_of!(PhysicsPage, air_temp), 288);
        assert_eq!(offset_of!(PhysicsPage, brake_temp), 348);
        assert_eq!(offset_of!(PhysicsPage, clutch), 364);
        assert_eq!(offset_of!(PhysicsPage, tc_in_action), 672);

        assert_eq!(offset_of!(GraphicsPage, completed_laps), 132);
        assert_eq!(offset_of!(GraphicsPage, i_current_time), 140);
        assert_eq!(offset_of!(GraphicsPage, normalized_car_position), 248);
        assert_eq!(offset_of!(GraphicsPage, player_car_id), 1216);
        assert_eq!(offset_of!(GraphicsPage, is_in_pit_lane), 1236);
        assert_eq!(offset_of!(GraphicsPage, is_valid_lap), 1408);
        assert_eq!(offset_of!(GraphicsPage, track_status), 1416);

        assert_eq!(offset_of!(StaticPage, car_model), 68);
        assert_eq!(offset_of!(StaticPage, track), 134);
    }

    #[test]
    fn converts_pages_to_frame() {
        let (p, g, s) = pages();
        let frame = frame(1.5, &p, &g, Arc::new(conditions(&p, &g, &s)));
        assert_eq!(frame.status, GameStatus::Live);
        assert_eq!(frame.sample.gear, 4);
        assert_eq!((frame.sample.x, frame.sample.y, frame.sample.z), (10.0, 20.0, 30.0));
        assert!(frame.sample.in_pits && frame.sample.is_valid_lap);
        assert_eq!(frame.conditions.car, "mercedes_amg_gt3");
        assert_eq!(frame.conditions.track_status, "OPTIMUM");
    }
}
