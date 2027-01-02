//! What the booklet says of each setting: what it does, and when one might
//! want it otherwise.

use super::pictures::Of;
use crate::ui::options::Item;

pub(super) fn about(of: Of) -> &'static str {
    let Of::Item(item) = of else {
        return match of {
            Of::Hdr => "Lava, lamps and the sun brighter than white, if your display can.",
            _ => "",
        };
    };
    match item {
        Item::Volume => "How loud everything is.",
        Item::Weather => "Wind, rain, thunder and water, next to the rest.",
        Item::Mouse => "How far you turn when you move the mouse.",
        Item::InvertY => "Push the mouse away to look down, as in an aircraft.",
        Item::Fov => "How much you see to all sides. More makes things look smaller.",
        Item::Goals => "Only tell you when you've reached one, or show what's next as well.",
        Item::Bright => "For a bright room or a dark one. What's dark changes most.",
        Item::Tape => "Flicker and wobble in the backrooms. Less, if it troubles you.",
        Item::Fullscreen => "Fill the whole screen with the game.",
        Item::Updates => "Fetch new versions when they're out, for the next start.",
        Item::Preset => "All of this chapter at once. Light is for slow computers.",
        Item::Lines => "Fewer lines are faster. Menus stay sharp.",
        Item::Distance => "How far off every stud is drawn. Beyond, things get simpler.",
        Item::Clouds => "How finely clouds are drawn.",
        Item::Shadows => "How sharp they are, and how far off there are some.",
        Item::Smooth => "No stair steps on slanted edges.",
        Item::Corners => "A little shade where things meet.",
        Item::Detail => "Small studs, rough stone, reflections and hot air.",
        Item::FarBlur => "What's far away is a little out of focus.",
        Item::Vsync => "Never shows halves of two pictures at once.",
        Item::Fps => "The most pictures a second. Fewer keep a laptop cool.",
    }
}
