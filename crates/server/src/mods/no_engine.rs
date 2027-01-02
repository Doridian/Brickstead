//! In the browser there are no folders for packs, and so no mods to run.

use super::run::Step;

pub(super) const PORTION: u64 = 1;

pub(super) enum Machine {}

#[derive(Clone, Default)]
pub(super) struct Pool;

impl Machine {
    pub fn new(_: &[u8], _: &[&str], _: &Pool) -> Result<Self, String> {
        Err("there are no mods in the browser".into())
    }

    pub fn begin(&mut self, _: u32) {
        match *self {}
    }

    pub fn is_idle(&self) -> bool {
        match *self {}
    }

    pub fn answer(&mut self, _: i64) {
        match *self {}
    }

    pub fn go_on(&mut self, _: u64) -> (Step, u64) {
        match *self {}
    }

    pub fn read(&self, _: i64, _: i64) -> Option<&[u8]> {
        match *self {}
    }

    pub fn write(&mut self, _: i64, _: &[u8]) -> bool {
        match *self {}
    }
}
