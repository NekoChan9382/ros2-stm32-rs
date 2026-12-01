pub struct EmbassyDdsRuntime {}

impl DdsRuntime for EmbassyDdsRuntime {
    type SpawnerHandle = dyn Clock;
    type TimerHandle;
    type ClockHandle;

    fn spawner(&self) -> Self::SpawnerHandle {}
    fn timer(&self) -> Self::TimerHandle {}
    fn clock(&self) -> Self::ClockHandle {}
}
