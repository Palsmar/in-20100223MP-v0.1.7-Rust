use glam::{ivec3, vec3, IVec3, Vec3};
use indev::{Action, Entity, Player, Stack, World};

fn arena() -> World {
    let mut w = World::new(16, 16, 16);
    w.seed(41);
    w.spawn_animals = false;
    w.spawn_mobs = false;
    w.spawn = ivec3(8, 2, 8);
    for x in 0..16 {
        for z in 0..16 {
            w.set(ivec3(x, 1, z), 1, 0);
        }
    }
    w.relight();
    w
}

#[test]
fn targeting_respects_slab_height_and_solid_occlusion() {
    let mut w = arena();
    w.set(ivec3(8, 2, 7), 44, 0);
    w.set(ivec3(8, 2, 6), 4, 0);
    let lower = w.raycast(vec3(8.5, 2.25, 8.5), Vec3::NEG_Z, 4.).unwrap();
    let upper = w.raycast(vec3(8.5, 2.75, 8.5), Vec3::NEG_Z, 4.).unwrap();
    assert_eq!((lower.pos.z, lower.face, lower.distance), (7, 3, 0.5));
    assert_eq!((upper.pos.z, upper.distance), (6, 1.5));
    let p = Player::new("Steve", &w);
    w.spawn_entity(Entity::new(54, vec3(8.5, 2., 5.8)));
    assert!(w.target(&p).1.is_some());
    w.set(ivec3(8, 3, 7), 20, 0);
    assert!(w.target(&p).1.is_none());
}

#[test]
fn walking_steps_onto_a_slab_but_stops_at_wall() {
    let mut w = arena();
    let mut p = Player::new("Steve", &w);
    w.set(ivec3(8, 2, 7), 44, 0);
    w.set(ivec3(8, 2, 6), 1, 0);
    w.set(ivec3(8, 3, 6), 1, 0);
    for _ in 0..30 {
        w.move_player(&mut p, 1., 0., false);
    }
    assert!(
        (p.pos.y - 2.5).abs() < 0.001 && (p.pos.z - 7.3).abs() < 0.001,
        "{:?}",
        p.pos
    );
    w.move_player(&mut p, 0., 0., true);
    assert!(p.pos.y > 2.8 && !p.on_ground);
}

#[test]
fn slab_samples_the_light_above_even_across_chunk_boundaries() {
    let mut w = World::new(32, 32, 16);
    let slab = ivec3(15, 15, 8);
    let above = slab + IVec3::Y;
    w.set(slab, 44, 0);
    w.set(slab + IVec3::X, 4, 0);
    w.set(ivec3(3, 31, 3), 44, 0);
    w.relight();
    assert_eq!(w.sample_light(slab), 15);
    assert_eq!(w.sample_light(ivec3(3, 31, 3)), 15);
    assert_eq!(w.light[w.index(slab)], 0);
    w.set(above, 50, 5);
    assert_eq!(w.sample_light(slab) >> 4, 13);
    assert!(w.dirty.contains(&ivec3(1, 0, 0)));
    w.set(above, 1, 0);
    assert_eq!(w.sample_light(slab), 0);
}

#[test]
fn torch_removal_restores_darkness_without_a_full_relight() {
    let mut w = arena();
    for x in 0..16 {
        for z in 0..16 {
            w.set(ivec3(x, 5, z), 1, 0);
        }
    }
    let q = ivec3(7, 2, 7);
    assert_eq!(w.light_at(q), 0);
    w.set(q, 50, 5);
    assert_eq!(w.light_at(q + IVec3::X), 12);
    w.set(q, 0, 0);
    assert_eq!(w.light_at(q + IVec3::X), 0);
    w.set(q + IVec3::Y * 3, 0, 0);
    assert_eq!(w.light_at(q), 15);
}

#[test]
fn interrupted_mining_does_not_break_the_next_block_or_spend_a_tool() {
    let mut w = arena();
    let mut p = Player::new("Steve", &w);
    p.on_ground = true;
    p.inv.slots[0] = Stack::new(257, 1);
    let q = ivec3(8, 2, 6);
    w.set(q, 1, 0);
    w.act(&mut p, Action::Dig(q, 3, 0));
    w.act(&mut p, Action::Dig(q, 3, 2));
    for _ in 0..30 {
        w.tick(&mut [&mut p]);
    }
    w.act(&mut p, Action::Dig(q, 3, 3));
    assert_eq!((w.get(q), p.held().damage), (1, 0));
    w.act(&mut p, Action::Dig(q, 3, 0));
    for _ in 0..30 {
        w.tick(&mut [&mut p]);
        w.act(&mut p, Action::Dig(q, 3, 1));
    }
    assert_eq!((w.get(q), p.held().damage), (0, 1));
    assert!(w.entities.iter().any(|e| e.kind == 1 && e.stack.id == 4));
}

#[test]
fn survival_bow_consumes_ammo_and_arrow_does_not_tunnel() {
    let mut w = arena();
    let mut p = Player::new("Steve", &w);
    p.inv.slots[0] = Stack::new(261, 1);
    p.inv.slots[1] = Stack::new(262, 1);
    let wall = ivec3(8, 3, 6);
    w.set(wall, 4, 0);
    for _ in 0..2 {
        w.act(&mut p, Action::Use(IVec3::ZERO, 255));
    }
    for _ in 0..4 {
        w.tick(&mut [&mut p]);
    }
    assert_eq!(w.entities.len(), 1);
    assert_eq!(w.entities[0].stuck, wall);
    assert!(p.inv.slots[1].empty());
}

#[test]
fn fluid_falls_without_duplication_and_sponge_removes_water() {
    let mut w = arena();
    let q = ivec3(8, 4, 8);
    w.set(q, 8, 0);
    for _ in 0..12 {
        w.tick(&mut []);
    }
    assert!(matches!(w.get(q - IVec3::Y * 2), 8 | 9));
    assert_eq!(w.blocks.iter().filter(|&&b| b == 8 || b == 9).count(), 1);
    w.set(q, 19, 0);
    assert_eq!(w.get(q - IVec3::Y * 2), 0);
}
