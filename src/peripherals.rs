use fugit::RateExtU32;

use stm32_eth::EthPins;
use stm32_eth::dma::{EthernetDMA, RxRingEntry, TxRingEntry};
use stm32_eth::hal::{gpio::GpioExt, rcc::RccExt};
use stm32_eth::stm32::Peripherals;
use stm32_eth::{
    PartsIn,
    hal::{gpio::*, rcc::Clocks},
};

struct Gpio {
    pub gpioa: gpioa::Parts,
    pub gpiob: gpiob::Parts,
    pub gpioc: gpioc::Parts,
    pub gpiog: gpiog::Parts,
}

type RefClk = PA1<Input>;
type Crs = PA7<Input>;
type TxEn = PG11<Input>;
type TxD0 = PG13<Input>;
type TxD1 = PB13<Input>;
type RxD0 = PC4<Input>;
type RxD1 = PC5<Input>;

pub fn setup_ethernet<'rx, 'tx>(
    rx_ring: &'rx mut [RxRingEntry],
    tx_ring: &'tx mut [TxRingEntry],
) -> EthernetDMA<'rx, 'tx> {
    let p = Peripherals::take().unwrap();
    let mut cp = cortex_m::Peripherals::take().unwrap();
    let (clocks, eth_pins, ethernet) = setup_peripherals(p);
    defmt::info!("Clock/GPIO ready: HCLK={} Hz", clocks.hclk().raw());

    cp.SYST
        .set_clock_source(cortex_m::peripheral::syst::SystClkSource::Core);
    cp.SYST.set_reload(clocks.hclk().raw() / 1000 - 1);
    cp.SYST.clear_current();
    cp.SYST.enable_counter();
    cp.SYST.enable_interrupt();

    defmt::info!("Ethernet initialization starting");
    let stm32_eth::Parts {
        dma: eth_dma,
        mac: _,
        ptp: _,
    } = stm32_eth::new(
        ethernet,
        &mut rx_ring[..],
        &mut tx_ring[..],
        clocks,
        eth_pins,
    )
    .unwrap();
    defmt::info!("Ethernet initialization complete");
    eth_dma
}

fn setup_peripherals(
    p: Peripherals,
) -> (
    Clocks,
    EthPins<RefClk, Crs, TxEn, TxD0, TxD1, RxD0, RxD1>,
    PartsIn,
) {
    let ethernet = PartsIn {
        dma: p.ETHERNET_DMA,
        mac: p.ETHERNET_MAC,
        mmc: p.ETHERNET_MMC,
        ptp: p.ETHERNET_PTP,
    };
    let rcc = p.RCC.constrain();

    let clocks = rcc.cfgr.sysclk(96.MHz()).hclk(96.MHz()).freeze();

    let gpio = Gpio {
        gpioa: p.GPIOA.split(),
        gpiob: p.GPIOB.split(),
        gpioc: p.GPIOC.split(),
        gpiog: p.GPIOG.split(),
    };

    let eth_pins = EthPins {
        ref_clk: gpio.gpioa.pa1,
        crs: gpio.gpioa.pa7,
        tx_en: gpio.gpiog.pg11,
        tx_d0: gpio.gpiog.pg13,
        tx_d1: gpio.gpiob.pb13,
        rx_d0: gpio.gpioc.pc4,
        rx_d1: gpio.gpioc.pc5,
    };

    (clocks, eth_pins, ethernet)
}
