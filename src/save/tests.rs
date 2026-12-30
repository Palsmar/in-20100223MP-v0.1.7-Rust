use super::*;
use crate::Stack;
use glam::{ivec3, vec3};

fn file(name: &str) -> std::path::PathBuf {
    std::env::temp_dir().join(format!("indev-{}-{name}.mclevel", std::process::id()))
}

#[test]
fn non_square_map_preserves_inventory_and_entity_ownership() {
    let path = file("level");
    let mut w = World::new(16, 12, 24);
    w.name = "Mägi".into();
    w.spawn = ivec3(4, 6, 16);
    let furnace = ivec3(7, 6, 21);
    w.set(furnace, 62, 4);
    let c = w.containers.get_mut(&furnace).unwrap();
    c.slots[0] = Stack::new(15, 9);
    c.burn = 42;
    c.cook = 19;
    let mut p = Player::new("Alex", &w);
    p.pos = vec3(3.2, 6.0, 12.5);
    p.inv.armor[0] = Stack {
        id: 310,
        count: 1,
        damage: 12,
    };
    p.inv.slots[3] = Stack::new(261, 1);
    p.inv.selected = 3;
    w.spawn_entity(Entity::new(90, p.pos));
    w.entities.clear();
    let skeleton = w.spawn_entity(Entity::new(51, vec3(4., 4., 4.)));
    let mut arrow = Entity::new(10, vec3(5., 4., 4.));
    arrow.owner = skeleton;
    arrow.on_ground = true;
    arrow.stuck = furnace;
    arrow.in_tile = 62;
    w.spawn_entity(arrow);
    w.relight();
    save(&path, &w, Some(&p)).unwrap();
    let (loaded, player) = load(&path).unwrap();
    fs::remove_file(path).unwrap();
    let player = player.unwrap();
    assert_eq!((loaded.name, loaded.spawn), (w.name, w.spawn));
    assert_eq!(loaded.blocks, w.blocks);
    assert_eq!(loaded.data, w.data);
    assert_eq!(loaded.entities[1].owner, loaded.entities[0].id);
    assert_eq!(loaded.entities[1].stuck, furnace);
    let c = &loaded.containers[&furnace];
    assert_eq!((c.burn, c.cook, c.slots[0]), (42, 19, Stack::new(15, 9)));
    assert!(player.pos.distance(p.pos) < 1e-5);
    assert_eq!(player.inv.armor, p.inv.armor);
    assert_eq!(player.held(), p.held());
}

#[test]
fn legacy_eye_position_lands_on_the_floor_not_inside_it() {
    let path = file("floor");
    let mut w = World::new(16, 16, 16);
    w.set(ivec3(8, 4, 8), 1, 0);
    w.set(ivec3(8, 7, 8), 5, 0);
    let mut p = Player::new("Player", &w);
    p.pos = glam::vec3(8.5, 6.5 - 1.62, 8.5);
    save(&path, &w, Some(&p)).unwrap();
    let (mut loaded, player) = load(&path).unwrap();
    fs::remove_file(path).unwrap();
    let mut player = player.unwrap();
    for _ in 0..20 {
        loaded.move_player(&mut player, 0., 0., false);
    }
    assert_eq!(player.pos.y, 5.);
    assert!(player.on_ground);
    loaded.set(ivec3(8, 4, 8), 44, 0);
    assert_eq!(loaded.clear_spawn(glam::vec3(8.5, 4.4, 8.5)).y, 4.5);
}

#[test]
fn failed_java_house_search_does_not_spawn_the_player_above_the_clouds() {
    let path = file("spawn");
    let mut w = World::new(16, 16, 16);
    w.spawn = ivec3(4, 115, 8);
    w.set(ivec3(4, 6, 8), 2, 0);
    save(&path, &w, None).unwrap();
    let (loaded, _) = load(&path).unwrap();
    fs::remove_file(path).unwrap();
    let p = Player::new("Steve", &loaded);
    assert_eq!(p.pos, vec3(4.5, 7., 8.5));
}

#[test]
fn interrupted_save_cannot_replace_the_last_good_copy() {
    let path = file("atomic");
    let mut world = World::new(8, 8, 8);
    world.set(ivec3(1, 2, 3), 17, 0);
    save(&path, &world, None).unwrap();
    world.data.pop();
    assert_eq!(
        save(&path, &world, None).unwrap_err().kind(),
        io::ErrorKind::InvalidData
    );
    assert_eq!(load(&path).unwrap().0.get(ivec3(1, 2, 3)), 17);
    let file = fs::OpenOptions::new().write(true).open(&path).unwrap();
    file.set_len(file.metadata().unwrap().len() - 3).unwrap();
    assert!(load(&path).is_err());
    fs::remove_file(path).unwrap();
}
