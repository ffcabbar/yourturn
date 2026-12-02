//! The three things an agent can tell us.

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Event {
    /// The agent finished its turn. Now it is your turn.
    Done,
    /// The agent is blocked on you: a permission prompt or a question.
    Attention,
    /// You sent a new prompt. Whatever is playing should stop.
    Prompt,
}

impl Event {
    pub fn parse(text: &str) -> Option<Event> {
        match text {
            "done" => Some(Event::Done),
            "attention" => Some(Event::Attention),
            "prompt" => Some(Event::Prompt),
            _ => None,
        }
    }

    pub fn name(self) -> &'static str {
        match self {
            Event::Done => "done",
            Event::Attention => "attention",
            Event::Prompt => "prompt",
        }
    }
}
