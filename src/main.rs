#![no_std]
#![no_main]

use core::cell::RefCell;

use defmt_rtt as _;
use panic_probe as _;

use num_traits::Float;

use stm32h7xx_hal::{
    delay::{Delay, DelayExt},
    gpio::GpioExt,
    hal::blocking::delay::DelayMs,
    i2c::{I2c, I2cExt},
    pac::{self, I2C1},
    prelude::*,
    pwr::PwrExt,
    rcc::RccExt,
};

const DISPLAY_CX: usize = SSD1306_WIDTH / 2;
const DISPLAY_CY: usize = SSD1306_HEIGHT / 2;

#[cortex_m_rt::entry]
fn main() -> ! {
    let cp = cortex_m::Peripherals::take().unwrap();
    let dp = pac::Peripherals::take().unwrap();

    let pwr = dp.PWR.constrain();
    let pwrcfg = pwr.freeze();

    let rcc = dp.RCC.constrain();
    let ccdr = rcc.sys_ck(100.MHz()).freeze(pwrcfg, &dp.SYSCFG);

    let mut delay = cp.SYST.delay(ccdr.clocks);

    let timer = dp
        .TIM2
        .tick_timer(1.MHz(), ccdr.peripheral.TIM2, &ccdr.clocks);

    let gpiob = dp.GPIOB.split(ccdr.peripheral.GPIOB);

    defmt::trace!("Using PB8 as SCL and PB7 as SDA for I2C1");
    let scl = gpiob.pb8.into_alternate_open_drain();
    let sda = gpiob.pb7.into_alternate_open_drain();
    let mut i2c = dp
        .I2C1
        .i2c((scl, sda), 100.kHz(), ccdr.peripheral.I2C1, &ccdr.clocks);

    defmt::trace!("Scanning I2C1 devices...");
    for address in 0x00..=0x7f {
        if i2c.write(address, &[0x00]).is_ok() {
            defmt::trace!("- Found {=u8:#x} ({})", address, address);
        }
    }

    let i2c = RefCell::new(i2c);

    let mut ssd1306 = Ssd1306::new(&i2c);
    let mut mpu6050 = Mpu6050::new_calibrated(
        &i2c,
        Mpu6050Calibration {
            acceleration: [-722, -89, 955],
            rotation: [-455, -155, -229],
        },
    );

    mpu6050.init(&mut delay).unwrap();
    ssd1306.init().unwrap();

    let points = [
        [-0.5, -0.5, 0.5],
        [0.5, -0.5, 0.5],
        [0.5, 0.5, 0.5],
        [-0.5, 0.5, 0.5],
        [-0.5, -0.5, -0.5],
        [0.5, -0.5, -0.5],
        [0.5, 0.5, -0.5],
        [-0.5, 0.5, -0.5],
    ];

    #[rustfmt::skip]
    let indices = [
        0, 1,
        1, 2,
        2, 3,
        3, 0,

        4, 5,
        5, 6,
        6, 7,
        7, 4,

        0, 4,
        1, 5,
        2, 6,
        3, 7,
    ];

    let mut last_time = timer.counter();
    let (mut roll, mut pitch, mut yaw) = (0., 0., 0.);
    let mut render = true;
    loop {
        let time = timer.counter();
        let passed = if time < last_time {
            u32::MAX - last_time + time
        } else {
            time - last_time
        };

        last_time = time;
        let dt = passed as f32 / 1_000_000.;

        let data = mpu6050.fetch().unwrap();

        const G: f32 = 9.80665;
        const ACCEL_FACTOR: f32 = 2. * G / i16::MAX as f32;
        let accel = data.acceleration.map(|v| v as f32 * ACCEL_FACTOR);
        let [ax, ay, az] = accel;

        let rx = ay.atan2(az);
        let ry = -ax.atan2((ay * ay + az * az).sqrt());

        const ROT_FACTOR: f32 = 250. / i16::MAX as f32;
        let rotation = data.rotation.map(|v| (v as f32 * ROT_FACTOR).to_radians());
        let [gx, gy, gz] = rotation;

        let alpha = 0.1;
        roll += gx * dt + (rx - roll) * alpha;
        pitch += gy * dt + (ry - pitch) * alpha;
        yaw += gz * dt;

        let points = points
            .map(|p| rotate_point(p, -pitch, Axis::X))
            .map(|p| rotate_point(p, roll, Axis::Y))
            .map(|p| rotate_point(p, -yaw, Axis::Z));

        //
        // RENDER
        //
        if render {
            ssd1306.clear();

            let display_points = points.map(get_display_point);
            for (x, y) in display_points {
                ssd1306.draw_point(x, y, 1);
            }

            for x in indices.chunks_exact(2) {
                let (i, j) = (x[0], x[1]);
                let (p1, p2) = (display_points[i], display_points[j]);
                ssd1306.draw_line(p1.0, p1.1, p2.0, p2.1);
            }

            ssd1306.render().unwrap();
        }

        render = !render;
        delay.delay_ms(10u16);
    }

    // let (mut x, mut y, mut z) = (0.5, -0.5, 0.0);
    // let (dx, dy) = get_display_point((x, y, z));
    //
    // let mut angle = 0f32;
    //
    // loop {
    //     let nx = x * angle.cos() - y * angle.sin();
    //     let ny = x * angle.sin() + y * angle.cos();
    //     let nz = z;
    //     let (dnx, dny) = get_display_point((nx, ny, nz));
    //
    //     ssd1306.clear();
    //     ssd1306.draw_point(dx, dy, 1);
    //     ssd1306.draw_point(dnx, dny, 1);
    //
    //     ssd1306.draw_line(dx, dy, dnx, dny);
    //
    //     for i in 0..128 {
    //         ssd1306.set_pixel(DISPLAY_CX, i, true);
    //         ssd1306.set_pixel(i, DISPLAY_CY, true);
    //     }
    //
    //     ssd1306.render().unwrap();
    //
    //     angle += 5f32.to_radians();
    //     delay.delay_ms(10u16);
    // }

    // const POLL_INTERVAL: u16 = 10;
    // loop {
    //     let data = mpu6050.fetch().unwrap();
    //     defmt::dbg!(&data);
    //
    //     // Get acceleration to specified range (it's in +- 2g range)
    //     const G: f32 = 9.80665;
    //     const AF: f32 = 2. * G / i16::MAX as f32;
    //     let accel_x = (data.acceleration[0] as f32) * AF;
    //     let accel_y = (data.acceleration[1] as f32) * AF;
    //     let accel_z = (data.acceleration[2] as f32) * AF;
    //     let magnitude = (accel_x * accel_x + accel_y * accel_y + accel_z * accel_z).sqrt();
    //     defmt::dbg!(accel_x, accel_y, accel_z, magnitude);
    //
    //     const RF: f32 = 250. / i16::MAX as f32;
    //     let rot_x = (data.rotation[0] as f32) * RF;
    //     let rot_y = (data.rotation[1] as f32) * RF;
    //     let rot_z = (data.rotation[2] as f32) * RF;
    //     defmt::dbg!(rot_x, rot_y, rot_z);
    //
    //     delay.delay_ms(POLL_INTERVAL);
    // }
}

fn get_display_point([x, y, z]: [f32; 3]) -> (usize, usize) {
    const SZ: f32 = 2.;
    const SCALE: f32 = 32.;

    let px = SCALE / (1. + z / SZ) * x;
    let py = SCALE / (1. + z / SZ) * y;

    let dx = DISPLAY_CX as isize + px as isize;
    let dy = DISPLAY_CY as isize + py as isize;
    (dx as usize, dy as usize)
}

enum Axis {
    X,
    Y,
    Z,
}

fn rotate_point(point: [f32; 3], angle: f32, axis: Axis) -> [f32; 3] {
    let (sign, i, j) = match axis {
        Axis::X => (1., 1, 2),  // Y, Z
        Axis::Y => (1., 0, 2),  // X, Z
        Axis::Z => (-1., 0, 1), // X, Y
    };

    let mut new_point = point;
    new_point[i] = point[i] * angle.cos() + sign * point[j] * angle.sin();
    new_point[j] = -sign * point[i] * angle.sin() + point[j] * angle.cos();
    new_point

    // let nx = x * angle.cos() - y * angle.sin();
    // let ny = x * angle.sin() + y * angle.cos();
    // let nz = z;
    // [nx, ny, nz]
}

const MPU6050_ADDRESS: u8 = 0x68;

#[derive(Debug, thiserror::Error)]
enum Mpu6050Error {
    #[error("I2C error")]
    I2C(stm32h7xx_hal::i2c::Error),
}

#[derive(Debug, Default)]
struct Mpu6050Calibration {
    acceleration: [i16; 3],
    rotation: [i16; 3],
}

impl defmt::Format for Mpu6050Calibration {
    fn format(&self, fmt: defmt::Formatter) {
        defmt::write!(
            fmt,
            "{{ acceleration: {}, rotation: {} }}",
            self.acceleration,
            self.rotation
        );
    }
}

#[derive(Debug)]
struct Mpu6050Data {
    acceleration: [i16; 3],
    temp: i16,
    rotation: [i16; 3],
}

impl defmt::Format for Mpu6050Data {
    fn format(&self, fmt: defmt::Formatter) {
        defmt::write!(
            fmt,
            "{{ acceleration: {}, temp: {}, rotation: {} }}",
            self.acceleration,
            self.temp,
            self.rotation
        );
    }
}

struct Mpu6050<'i2c> {
    i2c: &'i2c RefCell<I2c<I2C1>>,

    calibration: Mpu6050Calibration,
    calibrated: bool,
}

impl<'i2c> Mpu6050<'i2c> {
    #[allow(unused)]
    fn new(i2c: &'i2c RefCell<I2c<I2C1>>) -> Self {
        Self {
            i2c,

            calibration: Default::default(),
            calibrated: false,
        }
    }

    #[allow(unused)]
    fn new_calibrated(i2c: &'i2c RefCell<I2c<I2C1>>, calibration: Mpu6050Calibration) -> Self {
        Self {
            i2c,

            calibration,
            calibrated: true,
        }
    }

    fn init(&mut self, delay: &mut Delay) -> Result<(), Mpu6050Error> {
        defmt::trace!("Reset MPU6050");
        self.write_reg(0x6B, 0x80)?;
        delay.delay_ms(100u16);

        defmt::trace!("Wake up MPU6050");
        self.write_reg(0x6B, 0x00)?;
        delay.delay_ms(100u16);

        defmt::trace!("Set accelerometer ±2g");
        self.write_reg(0x1C, 0x00)?;

        defmt::trace!("Set gyro ±250°/s");
        self.write_reg(0x1B, 0x00)?;

        defmt::trace!("Set digital low-pass filter");
        self.write_reg(0x1A, 0x03)?;

        // defmt::trace!("Check WHOAMI register");
        // let who_am_i = &mut [0];
        // i2c.write_read(0x68, &[0x75], who_am_i).unwrap();
        // defmt::dbg!(who_am_i[0]);
        // defmt::trace!("WHOAMI: {:#x}", who_am_i[0]);

        if !self.calibrated {
            defmt::trace!("Calibrating MPU6050...");
            self.calibrate(delay)?;
        }

        Ok(())
    }

    fn write_reg(&self, reg: u8, value: u8) -> Result<(), Mpu6050Error> {
        self.i2c
            .borrow_mut()
            .write(MPU6050_ADDRESS, &[reg, value])
            .map_err(Mpu6050Error::I2C)
    }

    fn fetch(&self) -> Result<Mpu6050Data, Mpu6050Error> {
        let buf = &mut [0; 14];
        self.i2c
            .borrow_mut()
            .write_read(0x68, &[0x3B], buf)
            .map_err(Mpu6050Error::I2C)?;

        let mut data = buf
            .chunks_exact(2)
            .map(|v| i16::from_be_bytes([v[0], v[1]]));
        let acc_x = data.next().unwrap() + self.calibration.acceleration[0];
        let acc_y = data.next().unwrap() + self.calibration.acceleration[1];
        let acc_z = data.next().unwrap() + self.calibration.acceleration[2];
        let temp = data.next().unwrap();
        let gyro_x = data.next().unwrap() + self.calibration.rotation[0];
        let gyro_y = data.next().unwrap() + self.calibration.rotation[1];
        let gyro_z = data.next().unwrap() + self.calibration.rotation[2];

        let data = Mpu6050Data {
            acceleration: [acc_x, acc_y, acc_z],
            temp,
            rotation: [gyro_x, gyro_y, gyro_z],
        };

        Ok(data)
    }

    fn calibrate(&mut self, delay: &mut Delay) -> Result<(), Mpu6050Error> {
        let mut offsets = [0; 6];

        const N: usize = 64;
        for _ in 0..N {
            let data = self.fetch()?;
            for i in 0..3 {
                offsets[i] += data.acceleration[i] as isize;
                offsets[i + 3] += data.rotation[i] as isize;
            }

            // Wait for some new data
            delay.delay_ms(20u16);
        }

        let offsets = offsets.map(|v| (-v / N as isize) as i16);
        let acceleration = [offsets[0], offsets[1], offsets[2] + 16384];
        let rotation = [offsets[3], offsets[4], offsets[5]];

        let calibration = Mpu6050Calibration {
            acceleration,
            rotation,
        };

        self.calibration = calibration;
        self.calibrated = true;
        Ok(())
    }
}

const SSD1306_ADDRESS: u8 = 0x3C;
const SSD1306_WIDTH: usize = 128;
const SSD1306_HEIGHT: usize = 64;
const SSD1306_BUFFER_SIZE: usize = SSD1306_WIDTH * SSD1306_HEIGHT / 8;
const SSD1306_PACKET_SIZE: usize = 32;

#[derive(Debug, thiserror::Error)]
enum Ssd1306Error {
    #[error("I2C error")]
    I2C(stm32h7xx_hal::i2c::Error),
}

struct Ssd1306<'i2c> {
    i2c: &'i2c RefCell<I2c<I2C1>>,

    buffer: [u8; SSD1306_BUFFER_SIZE],
}

impl<'i2c> Ssd1306<'i2c> {
    fn new(i2c: &'i2c RefCell<I2c<I2C1>>) -> Self {
        Self {
            i2c,

            buffer: [0; SSD1306_BUFFER_SIZE],
        }
    }

    fn send_command(&self, command: u8) -> Result<(), Ssd1306Error> {
        self.i2c
            .borrow_mut()
            .write(SSD1306_ADDRESS, &[0x00, command])
            .map_err(Ssd1306Error::I2C)
    }

    fn send_data(&self, data: &[u8]) -> Result<(), Ssd1306Error> {
        let mut packet = [0; SSD1306_PACKET_SIZE + 1];
        packet[0] = 0x40; // Data = 1
        packet[1..].copy_from_slice(data);
        self.i2c
            .borrow_mut()
            .write(SSD1306_ADDRESS, &packet)
            .map_err(Ssd1306Error::I2C)
    }

    fn init(&self) -> Result<(), Ssd1306Error> {
        #[rustfmt::skip]
        const INIT_SEQ: [u8; 31] = [
            // Display Off
            0xAE,
            // Set display clock divide ratio
            0xD5, 0x80,
            // Set multiplex ratio
            0xA8, 0x3F,
            // Set display offset
            0xD3, 0x00,
            // Set display start line
            0x40,
            // Set charge pump
            0x8D, 0x14,
            // Set memory adressing mode
            0x20, 0x00,
            // Set column address space
            0x21, 0x00, 0x7F,
            // Set page address space
            0x22, 0x00, 0x07,
            // Set segment re-map
            0xA1,
            // Set COM output scan direction
            0xC8,
            // Set COM hardware configuration
            0xDA, 0x12,
            // Set contrast
            0x81, 0xCF,
            // Set pre-charge period
            0xD9, 0xF1,
            // Set VCOMH deselect level
            0xDB, 0x40,
            // Set all pixels off
            0xA4,
            // Set normal display
            0xA6,
            // Display On
            0xAF,
        ];

        for x in INIT_SEQ {
            self.send_command(x)?;
        }

        Ok(())
    }

    fn render(&mut self) -> Result<(), Ssd1306Error> {
        for chunk in self.buffer.chunks(SSD1306_PACKET_SIZE) {
            self.send_data(chunk)?;
        }

        Ok(())
    }

    fn clear(&mut self) {
        self.buffer.fill(0);
    }

    fn set_pixel(&mut self, x: usize, y: usize, value: bool) {
        if x >= SSD1306_WIDTH || y >= SSD1306_HEIGHT {
            return;
        }

        let address = y / 8 * SSD1306_WIDTH + x;
        let shift = y & 0b111;

        if value {
            self.buffer[address] |= 1 << shift;
        } else {
            self.buffer[address] &= !(1 << shift);
        }
    }

    fn draw_point(&mut self, x: usize, y: usize, r: usize) {
        for px in x.saturating_sub(r)..(x + r + 1).min(SSD1306_WIDTH) {
            for py in y.saturating_sub(r)..(y + r + 1).min(SSD1306_HEIGHT) {
                self.set_pixel(px, py, true);
            }
        }
    }

    fn draw_line(&mut self, x1: usize, y1: usize, x2: usize, y2: usize) {
        // let x1 = x1.min(SSD1306_WIDTH);
        // let x2 = x2.min(SSD1306_WIDTH);
        // let y1 = y1.min(SSD1306_HEIGHT);
        // let y2 = y2.min(SSD1306_HEIGHT);

        let dx = x2.abs_diff(x1) as isize;
        let dy = y2.abs_diff(y1) as isize;

        let sx = if x1 < x2 { 1 } else { -1 };
        let sy = if y1 < y2 { 1 } else { -1 };

        let mut error = dx - dy;
        let (mut x, mut y) = (x1 as isize, y1 as isize);
        loop {
            self.set_pixel(x as usize, y as usize, true);
            if x as usize == x2 && y as usize == y2 {
                break;
            }

            let e = error * 2;

            if e > -dy {
                error -= dy;
                x += sx;
            }

            if e < dx {
                error += dx;
                y += sy;
            }
        }
    }
}
