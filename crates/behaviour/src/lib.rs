//! L4: behaviour trees (`.bbehaviour`, graph domain `behaviour`): what a character does.
//!
//! - [`catalog::CATALOG`] holds the node kinds: the Root, flow nodes (Sequence, Selector,
//!   Parallel, Random and Weighted Choice), decorators (Invert, Repeat, Retry, Cooldown, Time
//!   Limit, Run Once, Condition), tasks (Wait, Move To, Look At, Play Animation, Play Sound, Set
//!   Value, Send Event, Spawn, Run Function), senses (Sight, Hearing), values, lists and maps.
//! - [`compile`] turns a graph into a [`Tree`]; the problems name their nodes.
//! - A [`Runner`] runs a tree for one object, a tick at a time, through a [`World`] the engine
//!   gives it: it reads where objects are and what the senses find, and asks the world to act.
//! - Tree values (a target, a last seen place, a list of places to visit) are the graph's declared
//!   variables, typed like a visual script's: one value, a list, or a map by text; scripts read and set them
//!   through the engine.
//!
//! Behaviour follows public descriptions of behaviour trees (composites, decorators, leaf tasks,
//! a shared value store, and conditions that stop running branches); no other engine's code or
//! wording is used. See `docs/graphs.md`.

#![deny(clippy::unwrap_used, clippy::expect_used, clippy::panic, clippy::unimplemented, clippy::todo, clippy::unreachable)]

pub mod catalog;
mod run;
mod tree;

pub use catalog::CATALOG;
pub use run::{Action, Answer, Face, Held, Runner, Status, Steer, World, turn_between};
pub use tree::{
    Data, DataNode, DataStep, Expr, Find, HearingSpec, Kind, KindCompiler, KindStep, ListChange, MAX_ITEMS, MAX_RANGE, MAX_TEXT, MAX_VALUES, MapChange,
    SightSpec, Stops, TaskStep, Test, TextTest, Tree, TreeNode, Val, ValueDecl, compile, ordered_children,
};

#[cfg(test)]
mod tests;
