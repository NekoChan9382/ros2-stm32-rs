use embassy_stm32::{
    Peripherals, bind_interrupts,
    eth::{Ethernet, GenericPhy, InterruptHandler, PacketQueue, Sma},
    peripherals::{ETH, ETH_SMA},
    rcc::{APBPrescaler, Pll, PllMul, PllPDiv, PllPreDiv, PllSource, Sysclk},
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

pub type EthDevice<'a> = Ethernet<'a, ETH, GenericPhy<Sma<'a, ETH_SMA>>>;

pub fn setup_ethernet<'a>(
    p: Peripherals,
    queue: &'a mut PacketQueue<4, 4>,
    mac: [u8; 6],
) -> EthDevice<'a> {
    Ethernet::new(
        queue, p.ETH, EthIrqs, p.PA1, p.PA7, p.PC4, p.PC5, p.PG13, p.PB13, p.PG11, mac, p.ETH_SMA,
        p.PA2, p.PC1,
    )
}
