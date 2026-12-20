//! meister-catalog-tui — the catalogue surface for SFW
//! game-making over meister's game catalogue.
//!
//! One engine, two presentations (dual-usability, the
//! fleet TUI pattern of meister-console and ardor-tui):
//!
//! - the **engine** (`catalogue`, `facets`, `select`):
//!   fail-closed catalogue loading, the three-axis facet
//!   model (genre · animation category · language/framework
//!   stack, with single vs hybrid as a first-class stack
//!   property), and selection into a build configuration
//!   (`meister-build-config/1`) that meister's scaffolding
//!   consumes;
//! - the **hand surface** (`app`, `screens`): a ratatui
//!   browser over the same engine — facet filtering, entry
//!   detail, selection;
//! - the **code surface** (`line`): the same acts as
//!   JSON-emitting line commands.
//!
//! The browse state (filter + selection) is one
//! serialisable shape shared by both surfaces; neither
//! holds state the other cannot express. SFW data only:
//! the catalogue this reads is meister's own, and nothing
//! crosses from the other lane's catalogue (Bloch).

pub mod app;
pub mod catalogue;
pub mod facets;
pub mod line;
pub mod screens;
pub mod select;
