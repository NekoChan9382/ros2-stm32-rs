use core::task::{Context, Waker};

use embassy_net_driver::Driver;
use embassy_stm32::{
    Peripherals, bind_interrupts,
    eth::{Ethernet, InterruptHandler, PacketQueue},
    rcc::{APBPrescaler, Pll, PllMul, PllPDiv, PllPreDiv, PllSource, Sysclk},
};
use smoltcp::{
    phy::{Device, DeviceCapabilities, Medium, RxToken, TxToken},
    time::Instant,
};

bind_interrupts!(struct EthIrqs {
    ETH => InterruptHandler;
});

pub fn init() -> Peripherals {
    let mut config = embassy_stm32::Config::default();
    // HSI 16 MHz / 8 * 192 / 4 = 96 MHz.
    config.rcc.pll_src = PllSource::HSI;
    config.rcc.pll = Some(Pll {
        prediv: PllPreDiv::DIV8,
        mul: PllMul::MUL192,
        divp: Some(PllPDiv::DIV4),
        divq: None,
        divr: None,
    });
    config.rcc.sys = Sysclk::PLL1_P;
    config.rcc.apb1_pre = APBPrescaler::DIV2;
    embassy_stm32::init(config)
}

pub fn setup_ethernet<'a>(
    p: Peripherals,
    queue: &'a mut PacketQueue<4, 4>,
    mac: [u8; 6],
) -> impl Device + 'a {
    let ethernet = Ethernet::new(
        queue, p.ETH, EthIrqs, p.PA1, p.PA7, p.PC4, p.PC5, p.PG13, p.PB13, p.PG11, mac, p.ETH_SMA,
        p.PA2, p.PC1,
    );

    SmoltcpDevice(ethernet)
}

struct SmoltcpDevice<D>(D);
struct SmoltcpRx<T>(T);
struct SmoltcpTx<T>(T);

impl<D: Driver> Device for SmoltcpDevice<D> {
    type RxToken<'a>
        = SmoltcpRx<D::RxToken<'a>>
    where
        Self: 'a;
    type TxToken<'a>
        = SmoltcpTx<D::TxToken<'a>>
    where
        Self: 'a;

    fn receive(&mut self, _now: Instant) -> Option<(Self::RxToken<'_>, Self::TxToken<'_>)> {
        // The network task polls on a timer, so the driver does not need to wake it.
        let mut cx = Context::from_waker(Waker::noop());
        self.0
            .receive(&mut cx)
            .map(|(rx, tx)| (SmoltcpRx(rx), SmoltcpTx(tx)))
    }

    fn transmit(&mut self, _now: Instant) -> Option<Self::TxToken<'_>> {
        let mut cx = Context::from_waker(Waker::noop());
        self.0.transmit(&mut cx).map(SmoltcpTx)
    }

    fn capabilities(&self) -> DeviceCapabilities {
        let driver = self.0.capabilities();
        let mut caps = DeviceCapabilities::default();
        caps.medium = Medium::Ethernet;
        caps.max_transmission_unit = driver.max_transmission_unit;
        caps.max_burst_size = driver.max_burst_size;
        caps
    }
}

impl<T: embassy_net_driver::RxToken> RxToken for SmoltcpRx<T> {
    fn consume<R, F: FnOnce(&[u8]) -> R>(self, f: F) -> R {
        self.0.consume(|frame| f(frame))
    }
}

impl<T: embassy_net_driver::TxToken> TxToken for SmoltcpTx<T> {
    fn consume<R, F: FnOnce(&mut [u8]) -> R>(self, len: usize, f: F) -> R {
        self.0.consume(len, f)
    }
}
