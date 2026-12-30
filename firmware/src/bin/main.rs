//! The Ascended Lotus's glow, in Rust: a XIAO ESP32-S3 watches an IR beam across the well, and when a stick
//! blocks it the noodle fades in and breathes; when the ember burns down past the beam, the light fades out.
//!
//! D0 (GPIO1) = IR LED through 100 Ω; D1 (GPIO2, ADC1) = the photodiode (cathode to 3V3) with 100 kΩ to GND;
//! D2 (GPIO3) = the noodle's NPN base through 1 kΩ.

#![no_std]
#![no_main]

use embedded_hal::pwm::SetDutyCycle;
use esp_backtrace as _;
use esp_hal::analog::adc::{Adc, AdcCalCurve, AdcConfig, AdcPin, Attenuation};
use esp_hal::delay::Delay;
use esp_hal::gpio::{DriveMode, Level, Output, OutputConfig};
use esp_hal::ledc::channel::{self, ChannelIFace};
use esp_hal::ledc::timer::{self, TimerIFace};
use esp_hal::ledc::{LSGlobalClkSource, Ledc, LowSpeed};
use esp_hal::peripherals::{ADC1, GPIO2};
use esp_hal::time::{Instant, Rate};
use esp_hal::Blocking;
use log::info;

esp_bootloader_esp_idf::esp_app_desc!();

const TICK_MS: u64 = 50;
const BLOCKED_FOR_MS: u64 = 1500; // a hand passing through doesn't light it
const CLEAR_FOR_MS: u64 = 4000; // nor does a flicker of smoke put it out
const FADE_IN_S: f32 = 3.0;
const FADE_OUT_S: f32 = 8.0;
const BREATH_S: f32 = 6.0;
const BREATH_LOW: f32 = 0.6;
const BLOCK_FRACTION: f32 = 0.5; // blocked when the beam is below half its clear level
const CLEAR_GUESS_MV: f32 = 1000.0; // the clear beam measured ~1216 on 12-29 (a stick: ~150), so a stick
                                    // already in at power-up still counts

type Receiver<'a> = AdcPin<GPIO2<'a>, ADC1<'a>, AdcCalCurve<ADC1<'a>>>;

/// The photodiode's millivolts, averaged over eight reads.
fn read_mv<'a>(adc: &mut Adc<'a, ADC1<'a>, Blocking>, pin: &mut Receiver<'a>) -> i32 {
    let mut sum = 0i32;
    for _ in 0..8 {
        sum += nb::block!(adc.read_oneshot(pin)).unwrap_or(0) as i32;
    }
    sum / 8
}

fn now_ms() -> u64 {
    Instant::now().duration_since_epoch().as_millis()
}

#[esp_hal::main]
fn main() -> ! {
    let peripherals = esp_hal::init(esp_hal::Config::default());
    esp_log::init_usb!(peripherals); // status lines on the USB-C port
    let delay = Delay::new();

    let mut emit = Output::new(peripherals.GPIO1, Level::Low, OutputConfig::default());

    let mut adc_config = AdcConfig::new();
    let mut recv: Receiver = adc_config
        .enable_pin_with_cal::<_, AdcCalCurve<ADC1>>(peripherals.GPIO2, Attenuation::_11dB)
        .expect("no ADC calibration on this chip");
    let mut adc = Adc::new(peripherals.ADC1, adc_config).expect("ADC1");

    let mut ledc = Ledc::new(peripherals.LEDC);
    ledc.set_global_slow_clock(LSGlobalClkSource::APBClk);
    let mut pwm_timer = ledc.timer::<LowSpeed>(timer::Number::Timer0);
    pwm_timer
        .configure(timer::config::Config {
            duty: timer::config::Duty::Duty12Bit,
            clock_source: timer::LSClockSource::APBClk,
            frequency: Rate::from_khz(5),
        })
        .expect("LEDC timer");
    let mut noodle = ledc.channel(channel::Number::Channel0, peripherals.GPIO3);
    noodle
        .configure(channel::config::Config {
            timer: &pwm_timer,
            duty_pct: 0,
            drive_mode: DriveMode::PushPull,
        })
        .expect("LEDC channel");
    let max = noodle.max_duty_cycle() as f32;
    // x in 0..1, gamma 2.2 so the fade looks even
    let mut glow = |x: f32| {
        let x = x.clamp(0.0, 1.0);
        let _ = noodle.set_duty_cycle((libm::powf(x, 2.2) * max) as u16);
    };

    // a lamp test at power-up
    for i in (0..=100).chain((0..=100).rev()) {
        glow(i as f32 / 100.0);
        delay.delay_millis(15);
    }

    let mut reference = CLEAR_GUESS_MV;
    let mut blocked = false;
    let mut lit = false;
    let mut since = now_ms(); // when `blocked` last changed
    let mut level = 0.0f32; // the noodle's brightness, 0..1, before breathing
    let mut last_print = 0u64;

    loop {
        let now = now_ms();

        emit.set_high();
        delay.delay_millis(3); // the photodiode into 100k is slow to settle
        let on = read_mv(&mut adc, &mut recv);
        emit.set_low();
        delay.delay_millis(3);
        let off = read_mv(&mut adc, &mut recv);
        let d = (on - off) as f32;

        // Follows the clear level down slowly (dust, an ageing LED), but holds while a stick blocks the beam:
        // a 100 s drift during a 40-minute burn would walk the reference down to the stick.
        if d > reference {
            reference = d;
        } else if !blocked {
            reference = reference * 0.9995 + d * 0.0005;
        }
        let b = reference > 50.0 && d < reference * BLOCK_FRACTION;
        if b != blocked {
            blocked = b;
            since = now;
        }
        if blocked && !lit && now - since >= BLOCKED_FOR_MS {
            lit = true;
        }
        if !blocked && lit && now - since >= CLEAR_FOR_MS {
            lit = false;
        }

        let step = TICK_MS as f32 / 1000.0;
        level = (level + if lit { step / FADE_IN_S } else { -step / FADE_OUT_S }).clamp(0.0, 1.0);
        let phase = 2.0 * core::f32::consts::PI * now as f32 / (BREATH_S * 1000.0);
        let breath = BREATH_LOW + (1.0 - BREATH_LOW) * 0.5 * (1.0 + libm::sinf(phase));
        glow(level * if lit { breath } else { 1.0 });

        if now - last_print >= 500 {
            last_print = now;
            info!(
                "on={} off={} diff={} ref={} blocked={} lit={} level={}",
                on, off, d as i32, reference as i32, blocked as u8, lit as u8, (level * 100.0) as i32
            );
        }
        delay.delay_millis(TICK_MS as u32);
    }
}
