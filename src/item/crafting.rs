use super::Stack;

// All registered recipes in this release are shaped. Crop the occupied area
// first so a recipe can start anywhere in either crafting grid. Keep interior
// holes and check the horizontal reflection, but not rotations.
pub(super) fn craft(input: &[Stack]) -> Stack {
    let side = match input.len() {
        4 => 2,
        9 => 3,
        _ => return Stack::default(),
    };
    let (mut left, mut top, mut right, mut bottom) = (side, side, 0, 0);
    for (i, s) in input.iter().enumerate() {
        if s.empty() {
            continue;
        }
        // Tile ingredients have wildcard metadata, item ingredients do not.
        if s.id >= 256 && s.damage != 0 {
            return Stack::default();
        }
        let (x, y) = (i % side, i / side);
        left = left.min(x);
        top = top.min(y);
        right = right.max(x + 1);
        bottom = bottom.max(y + 1);
    }
    if left == side {
        return Stack::default();
    }
    let width = right - left;
    let mut ids = [0; 9];
    let shape = &mut ids[..width * (bottom - top)];
    for (y, row) in shape.chunks_exact_mut(width).enumerate() {
        let start = (top + y) * side + left;
        for (id, s) in row.iter_mut().zip(&input[start..]) {
            if !s.empty() {
                *id = s.id;
            }
        }
    }
    let result = recipe(width, shape);
    if !result.empty() || width == 1 {
        return result;
    }
    for row in shape.chunks_exact_mut(width) {
        row.reverse();
    }
    recipe(width, shape)
}

fn recipe(width: usize, shape: &[u16]) -> Stack {
    // The width disambiguates single rows from columns of the same length.
    let m = shape[0];
    let (id, count) = match (width, shape) {
        (1, [17]) => (5, 4),
        (1, [5, 5]) => (280, 4),
        (1, [263, 280]) => (50, 4),
        (1, [265, 280, 288]) => (262, 4),
        (1, [39, 40, 281] | [40, 39, 281]) => (282, 1),
        (2, [5, 5, 5, 5]) => (58, 1),
        (2, [265, 0, 0, 318]) => (259, 1),
        (3, [4, 4, 4]) => (44, 3),
        (3, [296, 296, 296]) => (297, 1),
        (3, [5, 0, 5, 0, 5, 0]) => (281, 4),
        (3, [0, 280, 287, 280, 0, 287, 0, 280, 287]) => (261, 1),
        (3, [5, 5, 5, 5, 0, 5, 5, 5, 5]) => (54, 1),
        (3, [4, 4, 4, 4, 0, 4, 4, 4, 4]) => (61, 1),
        (3, [5, 5, 5, 5, 35, 5, 5, 5, 5]) => (321, 1),
        (3, [289, 12, 289, 12, 289, 12, 289, 12, 289]) => (46, 1),
        (1, [41]) => (266, 9),
        (1, [42]) => (265, 9),
        (1, [57]) => (264, 9),
        (3, _) if shape == [m; 9] => match m {
            266 => (41, 1),
            265 => (42, 1),
            264 => (57, 1),
            287 => (35, 1),
            _ => return Stack::default(),
        },
        _ => return equipment(width, shape, m),
    };
    Stack::new(id, count)
}

fn equipment(width: usize, shape: &[u16], m: u16) -> Stack {
    // RecipesTools and RecipesWeapons: sword, shovel, pickaxe, axe, hoe.
    let tools = match m {
        5 => [268, 269, 270, 271, 290],
        4 => [272, 273, 274, 275, 291],
        265 => [267, 256, 257, 258, 292],
        264 => [276, 277, 278, 279, 293],
        266 => [283, 284, 285, 286, 294],
        _ => [0; 5],
    };
    if tools[0] != 0 {
        let id = match width {
            1 if shape == [m, m, 280] => tools[0],
            1 if shape == [m, 280, 280] => tools[1],
            3 if shape == [m, m, m, 0, 280, 0, 0, 280, 0] => tools[2],
            2 if shape == [m, m, m, 280, 0, 280] => tools[3],
            2 if shape == [m, m, 0, 280, 0, 280] => tools[4],
            _ => 0,
        };
        if id != 0 {
            return Stack::new(id, 1);
        }
    }
    if width != 3 {
        return Stack::default();
    }
    let helmet = match m {
        35 => 298,
        51 => 302,
        265 => 306,
        264 => 310,
        266 => 314,
        _ => return Stack::default(),
    };
    let part = if shape == [m, m, m, m, 0, m] {
        0
    } else if shape == [m, 0, m, m, m, m, m, m, m] {
        1
    } else if shape == [m, m, m, m, 0, m, m, 0, m] {
        2
    } else if shape == [m, 0, m, m, 0, m] {
        3
    } else {
        return Stack::default();
    };
    Stack::new(helmet + part, 1)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn make<const N: usize>(ids: [u16; N]) -> Stack {
        craft(&ids.map(|id| Stack::new(id, 1)))
    }

    #[test]
    fn axe_mirrors_and_translates_but_does_not_rotate() {
        assert_eq!(
            make([0, 264, 264, 0, 280, 264, 0, 280, 0]),
            Stack::new(279, 1)
        );
        assert!(make([0, 280, 0, 0, 280, 264, 0, 264, 264]).empty());
        assert!(make([1, 264, 264, 0, 280, 264, 0, 280, 0]).empty());
    }

    #[test]
    fn two_by_two_grid_preserves_rows_and_metadata() {
        assert_eq!(make([0, 5, 0, 5]), Stack::new(280, 4));
        assert!(make([0, 0, 5, 5]).empty());
        assert_eq!(make([0, 265, 318, 0]), Stack::new(259, 1));
        let mut grid = [Stack::default(); 4];
        grid[3] = Stack {
            id: 17,
            count: 1,
            damage: 2,
        };
        assert_eq!(craft(&grid), Stack::new(5, 4));
        grid[1] = Stack {
            id: 263,
            count: 1,
            damage: 1,
        };
        grid[3] = Stack::new(280, 1);
        assert!(craft(&grid).empty());
    }

    #[test]
    fn indev_materials_are_not_modern_recipes() {
        assert_eq!(make([265, 0, 0, 280, 0, 0, 288, 0, 0]), Stack::new(262, 4));
        assert_eq!(make([51, 0, 51, 51, 0, 51, 0, 0, 0]), Stack::new(305, 1));
        assert!(make([36, 0, 36, 36, 0, 36, 0, 0, 0]).empty());
        assert_eq!(make([5, 5, 5, 5, 35, 5, 5, 5, 5]), Stack::new(321, 1));
    }
}
