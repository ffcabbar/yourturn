//! The four things yourturn can announce or react to.

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Event {
    /// The agent finished its turn. Now it is your turn.
    Done,
    /// The agent is blocked on you: a permission prompt or a question.
    Attention,
    /// The agent paused, but its background agents are still working. It is
    /// not your turn yet. Agents never send this one themselves: the hook
    /// turns a `done` into it (see `hook.rs`).
    Working,
    /// You sent a new prompt. Whatever is playing should stop.
    Prompt,
}

impl Event {
    pub fn parse(text: &str) -> Option<Event> {
        match text {
            "done" => Some(Event::Done),
            "attention" => Some(Event::Attention),
            "working" => Some(Event::Working),
            "prompt" => Some(Event::Prompt),
            _ => None,
        }
    }

    pub fn name(self) -> &'static str {
        match self {
            Event::Done => "done",
            Event::Attention => "attention",
            Event::Working => "working",
            Event::Prompt => "prompt",
        }
    }
}
