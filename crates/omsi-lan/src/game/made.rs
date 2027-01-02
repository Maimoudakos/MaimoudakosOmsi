//! Another player's bus as it is when it has just been made.

use super::*;

impl RemoteVehicle {
    /// Another player's bus that is here as itself, where `pose` has it.
    pub fn new(game: &mut LanGame, vehicle: omsi_sim::VehicleInstance, pose: &Pose) -> Self {
        let table = sync_table(game, &vehicle);
        Self::of(vehicle, table, pose)
    }

    pub(super) fn of(
        vehicle: omsi_sim::VehicleInstance,
        table: Arc<SyncTable>,
        pose: &Pose,
    ) -> Self {
        let mut animations = animation_sync::Animations::new(table.animations.clone());
        animations.turns = table.turns.clone();
        RemoteVehicle {
            vehicle,
            name: pose.name.clone(),
            table,
            target: (DVec3::new(pose.x, pose.y, pose.z), pose.heading as f64),
            rear: Vec::new(),
            pose_seen: (DVec3::new(pose.x, pose.y, pose.z), Instant::now()),
            doors: pose.doors.clone(),
            suspension: pose.suspension.clone(),
            values: pose.values.clone(),
            odometer: 0.0,
            horn: false,
            hof: None,
            shown: (String::new(), String::new()),
            stand_in: false,
            fallback: false,
            read_failed: None,
            made_gen: 0,
            made_known: Default::default(),
            made_reading: None,
            last: pose.clone(),
            made_as: (pose.bus.clone(), pose.paint.clone(), pose.content.clone()),
            track: Default::default(),
            vars: None,
            local_schema: None,
            remote_schema: None,
            synced: Default::default(),
            synced_strings: Default::default(),
            cars: Default::default(),
            car_synced: Default::default(),
            car_synced_strings: Default::default(),
            animations,
            parts: Default::default(),
            animation_time: None,
            texture_subscription: None,
            script_wait: (0, 0.0),
            string_names: None,
        }
    }
}
