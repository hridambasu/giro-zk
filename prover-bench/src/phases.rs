//! Collects the durations of the tracing spans that the prover opens.

use std::{
    sync::{Arc, Mutex},
    time::Instant,
};

use halo2_proofs::plonk::PHASE_SPAN_TARGET;
use tracing::{span, Metadata, Subscriber};
use tracing_subscriber::{
    layer::{Context, SubscriberExt},
    registry::LookupSpan,
    util::SubscriberInitExt,
    Layer,
};

type Durations = Vec<(&'static str, f64)>;

/// Adds up the time spent in each prover phase.
#[derive(Clone, Default)]
pub(crate) struct PhaseTimer {
    durations: Arc<Mutex<Durations>>,
}

struct Entered(Instant);

impl PhaseTimer {
    /// Creates a timer and registers it as the global tracing subscriber.
    pub(crate) fn install() -> Self {
        let timer = Self::default();
        tracing_subscriber::registry().with(timer.clone()).init();
        timer
    }

    /// Returns the durations since the last call, in seconds, and resets them.
    pub(crate) fn take(&self) -> Durations {
        std::mem::take(&mut self.durations.lock().unwrap())
    }
}

impl<S: Subscriber + for<'a> LookupSpan<'a>> Layer<S> for PhaseTimer {
    fn enabled(&self, metadata: &Metadata<'_>, _: Context<'_, S>) -> bool {
        metadata.target() == PHASE_SPAN_TARGET
    }

    fn on_enter(&self, id: &span::Id, ctx: Context<'_, S>) {
        let span = ctx.span(id).expect("span exists while entered");
        span.extensions_mut().replace(Entered(Instant::now()));
    }

    fn on_exit(&self, id: &span::Id, ctx: Context<'_, S>) {
        let span = ctx.span(id).expect("span exists while entered");
        let extensions = span.extensions();
        let Entered(start) = extensions.get().expect("span was entered");
        let elapsed = start.elapsed().as_secs_f64();

        let mut durations = self.durations.lock().unwrap();
        match durations.iter_mut().find(|(name, _)| *name == span.name()) {
            Some((_, total)) => *total += elapsed,
            None => durations.push((span.name(), elapsed)),
        }
    }
}
