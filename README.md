# STM32 Gyro Cube

Rust firmware for STM32H7 that draws a 3D wireframe cube on an OLED display. The
cube follows the orientation of the board.

![Wireframe cube rotating together with the board](docs/demo.gif)

## Features

- Own drivers for the MPU6050 accelerometer/gyroscope and the SSD1306 display
- Roll and pitch come from a complementary filter over accelerometer and gyroscope data
- 3D rotation, perspective projection and Bresenham line drawing without a graphics library
- `no_std`, logging through `defmt`

Yaw is integrated from the gyroscope alone, so it drifts over time.

## Hardware

- STM32H723ZG
- MPU6050, I²C address `0x68`
- SSD1306 OLED, 128x64, I²C address `0x3C`

Both devices share the I2C1 bus:

| Signal | Pin |
|---|---|
| SCL | PB8 |
| SDA | PB7 |

## Build and flash

Requires the `thumbv7em-none-eabihf` target and
[probe-rs](https://probe.rs).

```sh
rustup target add thumbv7em-none-eabihf
cargo run --release
```

## Calibration

`main` contains calibration offsets for one specific MPU6050. For another sensor,
replace `Mpu6050::new_calibrated` with `Mpu6050::new` and keep the board flat and
still during startup: the firmware will calibrate itself.
