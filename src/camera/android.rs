//! Android's cameras, through forge-app's `room_camera` (Camera2): the one that looks at the player
//! first. The pictures come as the sensor lies in the phone, and are turned upright here.

use std::time::Instant;

use forge_app::standalone::room_camera::{self, Picture, RoomCamera};

use super::{Camera, Device, Pace, Shot, Take, Turned};

/// The cameras there are.
pub(super) fn list() -> Vec<Device> {
    room_camera::list().into_iter().map(|(id, name)| Device { id, name }).collect()
}

struct Open(RoomCamera);

impl Camera for Open {
    fn is_gone(&self) -> bool {
        self.0.is_gone()
    }

    fn looks_at_player(&self) -> bool {
        self.0.is_front()
    }
}

/// Opens a camera by its id, or the first.
pub(super) fn open(id: &str, mut take: Take) -> Result<Box<dyn Camera>, String> {
    let all = list();
    let id = if id.is_empty() {
        all.first().map(|device| device.id.clone()).ok_or("No camera was found")?
    } else {
        id.to_owned()
    };
    let (mut pace, mut turned) = (Pace::default(), Turned::default());
    let picture = move |picture: &Picture<'_>| {
        if pace.due(Instant::now())
            && let Some(shot) = Shot::semi(
                (picture.y, picture.y_stride),
                [picture.u, picture.v],
                (picture.uv_stride, picture.uv_step),
                picture.size,
            )
        {
            take(&turned.take(&shot, picture.turn));
        }
    };
    let camera = room_camera::open(&id, Box::new(picture))
        .map_err(|e| format!("The camera did not start: {e}"))?;
    Ok(Box::new(Open(camera)))
}
