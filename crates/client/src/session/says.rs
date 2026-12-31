//! What the player does, as the server's told of it. (Edits, which show at
//! once, are in `session.rs`.)

use brickstead_common::cable::Cable;
use brickstead_common::fauna::Touch;
use brickstead_common::power::Input;
use brickstead_common::protocol::{ClientMsg, Kept, WireBrick};
use brickstead_common::shape::ShapeId;
use brickstead_common::survival::health::Harm;

use super::Session;

impl Session {
    pub fn shoot(&self, dir: glam::DVec3) {
        self.send(ClientMsg::Shoot(dir));
    }

    /// We start on a brick, or stop.
    pub fn mine(&self, brick: Option<WireBrick>) {
        self.send(ClientMsg::Mine(brick));
    }

    /// We've come to harm, by half hearts.
    pub fn hurt(&self, harm: Harm, halves: u8) {
        self.send(ClientMsg::Hurt(harm, halves));
    }

    /// Get up, having died.
    pub fn rise(&self) {
        self.send(ClientMsg::Rise);
    }

    /// Make a part to hold.
    pub fn make(&self, shape: ShapeId) {
        self.send(ClientMsg::Make(shape.0));
    }

    pub fn hit(&self, player: u32) {
        self.send(ClientMsg::Hit(player));
    }

    pub fn hit_foe(&self, foe: u16) {
        self.send(ClientMsg::HitFoe(foe));
    }

    /// Hold out food to an animal, or have a word with it if it's ours.
    pub fn greet(&self, animal: u16) {
        self.send(ClientMsg::Greet { animal });
    }

    /// Do something to one of the sea, with what's caught, or with a line.
    pub fn touch(&self, touch: Touch) {
        self.send(ClientMsg::Touch(touch));
    }

    /// Say `line` in the chat.
    pub fn chat(&self, line: String) {
        self.send(ClientMsg::Chat(line));
    }

    /// Ask to drive from the seat `seat`.
    pub fn board(&self, seat: WireBrick) {
        self.send(ClientMsg::Board(seat));
    }

    /// Get up by `bed` after dying.
    pub fn rest(&self, bed: WireBrick) {
        self.send(ClientMsg::Rest(bed));
    }

    /// Flip the switch `brick`.
    pub fn toggle(&self, brick: WireBrick) {
        self.send(ClientMsg::Toggle(brick));
    }

    pub fn board_construct(&self, id: u32, seat: WireBrick) {
        self.send(ClientMsg::BoardConstruct { id, seat });
    }

    pub fn settle(&self, id: u32) {
        self.send(ClientMsg::Settle { id });
    }

    /// Do away with construct `id`.
    pub fn cut(&self, id: u32) {
        self.send(ClientMsg::Cut { id });
    }

    /// Let go of a rope construct `id`'s tied up with.
    pub fn untie(&self, id: u32, rope: Cable) {
        self.send(ClientMsg::Untie { id, rope });
    }

    pub fn leave(&self) {
        self.send(ClientMsg::Leave);
    }

    pub fn drive(&self, input: Input) {
        self.send(ClientMsg::Drive(input));
    }

    /// Push construct `id` (we're walking into it).
    pub fn push(&self, p: crate::camera::Push) {
        self.send(ClientMsg::Push {
            id: p.id,
            at: p.at.to_array(),
            dir: p.dir.as_vec3().to_array(),
            speed: p.speed as f32,
        });
    }

    /// Have the server send columns up to `columns` off.
    pub fn reach(&self, columns: i32) {
        self.send(ClientMsg::Reach(columns as u8));
    }

    /// Tell the server what the player keeps, to save with them.
    pub fn keep(&self, kept: Kept) {
        self.send(ClientMsg::Keep(kept));
    }
}
