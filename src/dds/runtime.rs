use alloc::{boxed::Box, sync::Arc};
use core::sync::atomic::{AtomicBool, Ordering};
use core::time::Duration;
use core::{future::Future, pin::Pin};
use dust_dds::infrastructure::time::Time;
use dust_dds::runtime::{Clock, DdsRuntime, Spawner, TaskHandle, Timer};
use embassy_executor::SendSpawner;
use embassy_time::Duration as EmbassyDuration;
use embassy_time::Instant;

#[derive(Clone, Copy)]
pub struct EmbassyClock;

impl Clock for EmbassyClock {
    fn now(&self) -> Time {
        let instant = Instant::now();
        let sec = instant.as_secs();
        let nanosec = instant.as_nanos() - sec * 1_000_000_000;
        Time::new(sec.try_into().unwrap(), u32::try_from(nanosec).unwrap())
    }
}

#[derive(Clone, Copy)]
pub struct EmbassyTimer;

impl Timer for EmbassyTimer {
    async fn delay(&mut self, duration: Duration) {
        embassy_time::Timer::after_nanos(duration.as_nanos().try_into().unwrap()).await
    }
}

#[derive(Clone, Copy)]
pub struct EmbassyDdsSpawner {
    inner: SendSpawner,
}

type DdsFuture = Pin<Box<dyn Future<Output = ()> + Send + 'static>>;

pub struct EmbassyTaskHandle {
    finished: Arc<AtomicBool>,
}

impl TaskHandle for EmbassyTaskHandle {
    fn join(&self) {
        assert!(self.finished.load(Ordering::Acquire), "DDS task is running");
    }
}

#[embassy_executor::task]
async fn run_dds_future(future: DdsFuture, finished: Arc<AtomicBool>) {
    future.await;
    finished.store(true, Ordering::Release);
}

impl Spawner for EmbassyDdsSpawner {
    type TaskHandle = EmbassyTaskHandle;
    fn spawn(&self, f: impl Future<Output = ()> + Send + 'static) -> Self::TaskHandle {
        let finished = Arc::new(AtomicBool::new(false));
        let token =
            run_dds_future(Box::pin(f), Arc::clone(&finished)).expect("DDS task pool exhausted");
        self.inner.spawn(token);
        EmbassyTaskHandle { finished: finished }
    }
}

pub struct EmbassyDdsRuntime {
    spawner: EmbassyDdsSpawner,
}

impl EmbassyDdsRuntime {
    pub fn new(spawner: SendSpawner) -> Self {
        Self {
            spawner: EmbassyDdsSpawner { inner: spawner },
        }
    }
}

impl DdsRuntime for EmbassyDdsRuntime {
    type SpawnerHandle = EmbassyDdsSpawner;
    type TimerHandle = EmbassyTimer;
    type ClockHandle = EmbassyClock;

    fn spawner(&self) -> Self::SpawnerHandle {
        self.spawner
    }
    fn timer(&self) -> Self::TimerHandle {
        EmbassyTimer
    }
    fn clock(&self) -> Self::ClockHandle {
        EmbassyClock
    }
}
