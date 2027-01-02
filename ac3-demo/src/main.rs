use std::fmt::Display;

use ac3::{
    ac3::{Arc, ConstraintProvider},
    backtrack,
    variable_provider::{Variable, VariableProvider},
};
use rand::prelude::SmallRng;
use rand_seeder::Seeder;
use strum::{EnumCount, EnumIter, IntoEnumIterator};

/// Direction tracks relationships between tiles.
#[derive(Debug, Eq, PartialEq, Copy, Clone, EnumIter)]
pub enum Direction {
    Down,
    Left,
    Right,
    Up,
}

impl Direction {
    fn reverse(self) -> Direction {
        match self {
            Direction::Down => Direction::Up,
            Direction::Up => Direction::Down,
            Direction::Left => Direction::Right,
            Direction::Right => Direction::Left,
        }
    }
}

/// Define a position on the 2d map.
/// Assume that **Down the screen** is lower Y -- The bottom of the screen y = 0.
#[derive(Debug, Eq, PartialEq, Copy, Clone, Hash, Ord, PartialOrd)]
pub struct Coordinate {
    pub x: usize,
    pub y: usize,
}

impl Display for Coordinate {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "({}, {})", self.x, self.y)
    }
}

impl Coordinate {
    /// Make a coordinate
    #[allow(dead_code)]
    #[must_use]
    pub fn new(x: usize, y: usize) -> Self {
        Self { x, y }
    }

    /// Returns the direction `other` is in relation to `self`.
    #[must_use]
    pub fn is_adjacent(&self, other: &Self) -> Option<Direction> {
        let x_adjacent =
            (self.x > 0 && self.x - 1 == other.x) || (self.x < usize::MAX && self.x + 1 == other.x);
        let y_adjacent =
            (self.y > 0 && self.y - 1 == other.y) || (self.y < usize::MAX && self.y + 1 == other.y);

        if !(x_adjacent ^ y_adjacent) {
            None
        } else if self.x < other.x {
            Some(Direction::Right)
        } else if self.x > other.x {
            Some(Direction::Left)
        } else if self.y < other.y {
            Some(Direction::Up)
        } else {
            Some(Direction::Down)
        }
    }
}

/// Wang tiles documented as Left -> Right, Top -> Bottom (e.g. OutsideHWallInside is outside on
/// top, inside on bottom). Diagonals documented from top left or bottom left.
#[derive(Hash, Copy, Clone, Eq, PartialEq, Debug, EnumIter, EnumCount)]
pub(crate) enum Tile {
    Outside,
    Inside,
    OutsideVWallInside,
    InsideVWallOutside,
    OutsideHWallInside,
    InsideHWallOutside,
    OutsideBLCornerInside,
    InsideBLCornerOutside,
    OutsideBRCornerInside,
    InsideBRCornerOutside,
    OutsideTLCornerInside,
    InsideTLCornerOutside,
    OutsideTRCornerInside,
    InsideTRCornerOutside,
}

impl Display for Tile {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}", self.ch())
    }
}

// Tiles:
// ░
// ┌─┐
// │▓│
// └─┘
//  0    1    2    3    4    5    6    7     8    9
// '░', '┌', '─', '┐', '│', '▓', '└', '┘', '─', '│'
impl Tile {
    fn ch(&self) -> char {
        match self {
            Tile::Inside => '▓',
            Tile::Outside => '░',
            Tile::InsideHWallOutside | Tile::OutsideHWallInside => '─',
            Tile::OutsideVWallInside | Tile::InsideVWallOutside => '│',
            Tile::OutsideTLCornerInside | Tile::InsideTLCornerOutside => '┘',
            Tile::OutsideTRCornerInside | Tile::InsideTRCornerOutside => '└',
            Tile::OutsideBLCornerInside | Tile::InsideBLCornerOutside => '┐',
            Tile::OutsideBRCornerInside | Tile::InsideBRCornerOutside => '┌',
        }
    }
}

/// Collection of tiles and valid relationships to each other.
pub(crate) struct TileSet {
    /// Visual reference for what each tile is.
    pub tiles: Vec<Tile>,

    /// Tile index relation to other tile indexes by direction. E.g. `tiles`
    /// index 0 is relations index 0, and has `[up, down, left, right]` where `up`
    /// is a vec of indexes into `tiles`.
    pub relations: Vec<[Vec<bool>; 4]>,
}

/// Builds a list of bidirectional arcs between coordinates in a 2d grid.
#[must_use]
fn build_arcs(
    variables: &VariableProvider<Tile, Coordinate>,
    x_lim: usize,
    y_lim: usize,
) -> Vec<Arc> {
    let mut arcs = vec![];
    for x in 0..x_lim {
        for y in 0..y_lim {
            let base = variables.find_id(Coordinate::new(x, y)).unwrap();
            if x < x_lim - 1 {
                let other = variables.find_id(Coordinate::new(x + 1, y)).unwrap();
                arcs.push((base, other));
                arcs.push((other, base));
            }
            if y < y_lim - 1 {
                let other = variables.find_id(Coordinate::new(x, y + 1)).unwrap();
                arcs.push((base, other));
                arcs.push((other, base));
            }
        }
    }

    arcs
}

fn new_relation() -> [Vec<bool>; 4] {
    let tile_count = Tile::COUNT;
    // TODO: Replace this whole relations structure with a fn on Tile that checks up/left
    // relations, rather than storing everything.
    let relations = vec![false; tile_count];
    [
        relations.clone(),
        relations.clone(),
        relations.clone(),
        relations.clone(),
    ]
}

impl Default for TileSet {
    fn default() -> Self {
        Self::new()
    }
}

struct MirrorRelation {
    from: Tile,
    up: Vec<Tile>,
    left: Vec<Tile>,
}

impl TileSet {
    #[must_use]
    pub fn new() -> Self {
        // Tiles:
        // ░
        // ┌─┐
        // │▓│
        // └─┘
        //   0    1    2    3    4    5    6    7    8    9
        // ['░', '┌', '─', '┐', '│', '▓', '└', '┘', '─', '│'];
        let tiles = Tile::iter().collect::<Vec<Tile>>();

        // up down left right (where "up" means "this tile is below the provided one")
        let relations = tiles.iter().map(|_| new_relation()).collect();
        let mut new_tileset = Self { tiles, relations };

        new_tileset.add_relations();

        new_tileset
    }

    /// Add a bi-directional relationship between from and to elements.
    fn add_relation(&mut self, dir: Direction, from: Tile, to: &[Tile]) -> &mut Self {
        let reverse = dir.reverse();

        for to_tile in to {
            self.relations[from as usize][get_relation_index(dir)][*to_tile as usize] = true;
            self.relations[*to_tile as usize][get_relation_index(reverse)][from as usize] = true;
        }
        self
    }

    /// Document up & left relations in one call, mirroring them to generate bi-directional relationships
    fn add_mirror_relation(&mut self, from: Tile, up: &[Tile], left: &[Tile]) -> &mut Self {
        self.add_relation(Direction::Up, from, up)
            .add_relation(Direction::Left, from, left)
    }

    fn add_mirror_relations(&mut self, tile_relations: &[MirrorRelation]) -> &mut Self {
        for m in tile_relations {
            self.add_mirror_relation(m.from, &m.up, &m.left);
        }
        self
    }

    /// Set the tileset with basically a bunch of box drawing relationships.
    fn add_relations(&mut self) {
        self.add_mirror_relations(&[
            // Pure solid tiles
            MirrorRelation {
                from: Tile::Outside,
                up: vec![
                    Tile::Outside,
                    Tile::InsideHWallOutside,
                    Tile::OutsideTLCornerInside,
                    Tile::OutsideTRCornerInside,
                ],
                left: vec![
                    Tile::Outside,
                    Tile::InsideVWallOutside,
                    Tile::OutsideTLCornerInside,
                    Tile::OutsideBLCornerInside,
                ],
            },
            MirrorRelation {
                from: Tile::Inside,
                up: vec![
                    Tile::Inside,
                    Tile::OutsideHWallInside,
                    Tile::InsideTLCornerOutside,
                    Tile::InsideTRCornerOutside,
                ],
                left: vec![
                    Tile::Inside,
                    Tile::OutsideVWallInside,
                    Tile::InsideTLCornerOutside,
                    Tile::InsideBLCornerOutside,
                ],
            },
            // Straight walls (keep all 3 neighbors on mixed edges)
            MirrorRelation {
                from: Tile::OutsideVWallInside,
                up: vec![
                    Tile::OutsideVWallInside,
                    Tile::OutsideBRCornerInside,
                    Tile::InsideBLCornerOutside,
                ],
                left: vec![Tile::Outside],
            },
            MirrorRelation {
                from: Tile::InsideVWallOutside,
                up: vec![
                    Tile::InsideVWallOutside,
                    Tile::InsideBRCornerOutside,
                    Tile::OutsideBLCornerInside,
                ],
                left: vec![Tile::Inside],
            },
            MirrorRelation {
                from: Tile::OutsideHWallInside,
                up: vec![Tile::Outside],
                left: vec![
                    Tile::OutsideHWallInside,
                    Tile::OutsideBRCornerInside,
                    Tile::InsideTRCornerOutside,
                ],
            },
            MirrorRelation {
                from: Tile::InsideHWallOutside,
                up: vec![Tile::Inside],
                left: vec![
                    Tile::InsideHWallOutside,
                    Tile::InsideBRCornerOutside,
                    Tile::OutsideTRCornerInside,
                ],
            },
            // Corners (only connect to straight walls on mixed edges — no corner-to-corner)
            MirrorRelation {
                from: Tile::OutsideBLCornerInside,
                up: vec![Tile::Outside],
                left: vec![Tile::OutsideHWallInside],
            },
            MirrorRelation {
                from: Tile::InsideBLCornerOutside,
                up: vec![Tile::Inside],
                left: vec![Tile::InsideHWallOutside],
            },
            MirrorRelation {
                from: Tile::OutsideBRCornerInside,
                up: vec![Tile::Outside],
                left: vec![Tile::Outside],
            },
            MirrorRelation {
                from: Tile::InsideBRCornerOutside,
                up: vec![Tile::Inside],
                left: vec![Tile::Inside],
            },
            MirrorRelation {
                from: Tile::OutsideTLCornerInside,
                up: vec![Tile::InsideVWallOutside],
                left: vec![Tile::InsideHWallOutside],
            },
            MirrorRelation {
                from: Tile::InsideTLCornerOutside,
                up: vec![Tile::OutsideVWallInside],
                left: vec![Tile::OutsideHWallInside],
            },
            MirrorRelation {
                from: Tile::OutsideTRCornerInside,
                up: vec![Tile::OutsideVWallInside],
                left: vec![Tile::Outside],
            },
            MirrorRelation {
                from: Tile::InsideTRCornerOutside,
                up: vec![Tile::InsideVWallOutside],
                left: vec![Tile::Inside],
            },
        ]);
    }
}

/// Utility for indexing into relations.
fn get_relation_index(dir: Direction) -> usize {
    match dir {
        Direction::Up => 0,
        Direction::Down => 1,
        Direction::Left => 2,
        Direction::Right => 3,
    }
}

impl ConstraintProvider<Tile, Coordinate> for TileSet {
    fn check(
        &self,
        a: &Variable<Tile, Coordinate>,
        av: &Tile,
        b: &Variable<Tile, Coordinate>,
        bv: &Tile,
    ) -> bool {
        if let Some(dir) = a.identifier.is_adjacent(&b.identifier) {
            // TODO: Should consider making this safer.
            self.relations[*av as usize][get_relation_index(dir)][*bv as usize]
        } else {
            false
        }
    }
}

/// Inserts some data into the map to pre-seed some interesting shapes.
fn insert(
    variables: &mut VariableProvider<Tile, Coordinate>,
    bottom_left: Coordinate,
    tiles: Vec<Vec<Tile>>,
) {
    for (i_y, row) in tiles.iter().enumerate() {
        for (i_x, cell) in row.iter().enumerate() {
            if let Some(var) =
                variables.find_id(Coordinate::new(bottom_left.x + i_x, bottom_left.y + i_y))
            {
                variables.update_var(var, vec![*cell])
            }
        }
    }
}

fn main() {
    let args = std::env::args().collect::<Vec<String>>();
    let seed = args.get(1).map(String::as_str).unwrap_or("hello world o");
    println!("Seed with: {seed}");
    // TODO: The hashmap next domain value is not stable/doesn't use RNG.
    let mut rng = simple_rng(seed);

    let tiles = TileSet::new();
    let starting_domain = tiles.tiles.clone();
    let x_lim = 80;
    let y_lim = 40;

    let mut variables = VariableProvider::default();
    for x in 0..x_lim {
        for y in 0..y_lim {
            variables
                .add_var(Coordinate::new(x, y), starting_domain.clone())
                .unwrap();
        }
    }
    //
    // insert(
    //     &mut domains,
    //     Coordinate::new(5, 5),
    //     vec![
    //         vec![0, 0, 0, 0, 0],
    //         vec![0, 0, 0, 0, 0],
    //         vec![0, 0, 0, 0, 0],
    //         vec![0, 0, 0, 0, 0],
    //         vec![0, 0, 0, 0, 0],
    //     ],
    // );
    // insert(
    //     &mut domains,
    //     Coordinate::new(15, 5),
    //     vec![
    //         vec![0, 0, 0, 0, 0],
    //         vec![0, 0, 0, 0, 0],
    //         vec![0, 0, 0, 0, 0],
    //         vec![0, 0, 0, 0, 0],
    //         vec![0, 0, 0, 0, 0],
    //     ],
    // );
    // insert(
    //     &mut domains,
    //     Coordinate::new(25, 5),
    //     vec![
    //         vec![0, 0, 0, 0, 0],
    //         vec![0, 0, 0, 0, 0],
    //         vec![0, 0, 0, 0, 0],
    //         vec![0, 0, 0, 0, 0],
    //         vec![0, 0, 0, 0, 0],
    //     ],
    // );
    // insert(
    //     &mut domains,
    //     Coordinate::new(30, 5),
    //     vec![
    //         vec![0, 0, 0, 0, 0],
    //         vec![0, 0, 0, 0, 0],
    //         vec![0, 0, 0, 0, 0],
    //         vec![0, 0, 0, 0, 0],
    //         vec![0, 0, 0, 0, 0],
    //     ],
    // );
    //
    // insert(
    //     &mut domains,
    //     Coordinate::new(5, 10),
    //     vec![
    //         vec![
    //             0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0,
    //         ],
    //         vec![
    //             0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0,
    //         ],
    //         vec![
    //             0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0,
    //         ],
    //         vec![
    //             0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0,
    //         ],
    //         vec![
    //             0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0,
    //         ],
    //     ],
    // );
    //
    insert(
        &mut variables,
        Coordinate::new(28, 11),
        vec![
            vec![
                Tile::Inside,
                Tile::Inside,
                Tile::Inside,
                Tile::Inside,
                Tile::Inside,
                Tile::Inside,
                Tile::Inside,
                Tile::Inside,
                Tile::Inside,
                Tile::Inside,
                Tile::Inside,
                Tile::Inside,
                Tile::Inside,
                Tile::Inside,
                Tile::Inside,
                Tile::Inside,
                Tile::Inside,
                Tile::Inside,
                Tile::Inside,
                Tile::Inside,
                Tile::Inside,
                Tile::Inside,
            ],
            vec![
                Tile::Inside,
                Tile::Inside,
                Tile::Inside,
                Tile::Inside,
                Tile::Inside,
                Tile::Inside,
                Tile::Inside,
                Tile::Inside,
                Tile::Inside,
                Tile::Inside,
                Tile::Inside,
                Tile::Inside,
                Tile::Inside,
                Tile::Inside,
                Tile::Inside,
                Tile::Inside,
                Tile::Inside,
                Tile::Inside,
                Tile::Inside,
                Tile::Inside,
                Tile::Inside,
                Tile::Inside,
            ],
            vec![
                Tile::Inside,
                Tile::Inside,
                Tile::Inside,
                Tile::Inside,
                Tile::Inside,
                Tile::Inside,
                Tile::Inside,
                Tile::Inside,
                Tile::Inside,
                Tile::Inside,
                Tile::Inside,
                Tile::Inside,
                Tile::Inside,
                Tile::Inside,
                Tile::Inside,
                Tile::Inside,
                Tile::Inside,
                Tile::Inside,
                Tile::Inside,
                Tile::Inside,
                Tile::Inside,
                Tile::Inside,
            ],
            vec![
                Tile::Inside,
                Tile::Inside,
                Tile::Inside,
                Tile::Inside,
                Tile::Inside,
                Tile::Inside,
                Tile::Inside,
                Tile::Inside,
                Tile::Inside,
                Tile::Inside,
                Tile::Inside,
                Tile::Inside,
                Tile::Inside,
                Tile::Inside,
                Tile::Inside,
                Tile::Inside,
                Tile::Inside,
                Tile::Inside,
                Tile::Inside,
                Tile::Inside,
                Tile::Inside,
                Tile::Inside,
            ],
            vec![
                Tile::Inside,
                Tile::Inside,
                Tile::Inside,
                Tile::Inside,
                Tile::Inside,
                Tile::Inside,
                Tile::Inside,
                Tile::Inside,
                Tile::Inside,
                Tile::Inside,
                Tile::Inside,
                Tile::Inside,
                Tile::Inside,
                Tile::Inside,
                Tile::Inside,
                Tile::Inside,
                Tile::Inside,
                Tile::Inside,
                Tile::Inside,
                Tile::Inside,
                Tile::Inside,
                Tile::Inside,
            ],
            vec![
                Tile::Inside,
                Tile::Inside,
                Tile::Inside,
                Tile::Inside,
                Tile::Inside,
                Tile::Inside,
                Tile::Inside,
                Tile::Inside,
                Tile::Inside,
                Tile::Inside,
                Tile::Inside,
                Tile::Inside,
                Tile::Inside,
                Tile::Inside,
                Tile::Inside,
                Tile::Inside,
                Tile::Inside,
                Tile::Inside,
                Tile::Inside,
                Tile::Inside,
                Tile::Inside,
                Tile::Inside,
            ],
            vec![
                Tile::Inside,
                Tile::Inside,
                Tile::Inside,
                Tile::Inside,
                Tile::Inside,
                Tile::Inside,
                Tile::Inside,
                Tile::Inside,
                Tile::Inside,
                Tile::Inside,
                Tile::Inside,
                Tile::Inside,
                Tile::Inside,
                Tile::Inside,
                Tile::Inside,
                Tile::Inside,
                Tile::Inside,
                Tile::Inside,
                Tile::Inside,
                Tile::Inside,
                Tile::Inside,
                Tile::Inside,
            ],
        ],
    );
    //
    let arcs = build_arcs(&variables, x_lim, y_lim);

    let happy = backtrack::reduce(&mut variables, &arcs, &tiles, &mut rng);
    match happy {
        backtrack::Solution::Consistent => {
            print_domains(&variables, y_lim, x_lim);
        }
        backtrack::Solution::NoSolution => {
            println!("No solution found");
        }
    };
}

fn print_domains(variables: &VariableProvider<Tile, Coordinate>, y_lim: usize, x_lim: usize) {
    println!("Solution:");
    for y in (0..y_lim).rev() {
        print!("{y:>3} ");
        for x in 0..x_lim {
            let v = variables.find_var(Coordinate::new(x, y)).unwrap();
            if let Some(v) = v.possible_values().first() {
                print!("{}", v);
            } else {
                print!("x");
            }
        }
        println!();
    }
}

fn simple_rng(seed_str: &str) -> SmallRng {
    if seed_str.is_empty() {
        rand::make_rng()
    } else {
        Seeder::from(&seed_str).into_rng()
    }
}

#[cfg(test)]
mod test {
    use std::cmp::Ordering;
    use strum::IntoEnumIterator;

    use ac3::{ac3::ConstraintProvider, variable_provider::VariableProvider};

    use crate::Tile;

    use super::{Coordinate, Direction, TileSet};

    #[test]
    fn cmp_coordinates() {
        assert_eq!(
            Ordering::Less,
            Coordinate::new(1, 1).cmp(&Coordinate::new(2, 2))
        );
    }

    #[test]
    fn coordinate_is_adjacent() {
        let c0_0 = Coordinate::new(0, 0);
        let c1_1 = Coordinate::new(1, 1);
        let c0_1 = Coordinate::new(0, 1);
        assert_eq!(c0_0.is_adjacent(&c1_1), None);
        assert_eq!(c0_0.is_adjacent(&c0_1), Some(Direction::Up));
        assert_eq!(c0_1.is_adjacent(&c0_0), Some(Direction::Down));
        assert_eq!(c0_1.is_adjacent(&c1_1), Some(Direction::Right));
        assert_eq!(c1_1.is_adjacent(&c0_1), Some(Direction::Left));
    }

    #[test]
    fn new_tileset() {
        let t = TileSet::default();
        // TODO: Bad test.
        assert!(t.relations.len() > 4);
    }

    #[test]
    fn check_ignores_unrelated_coordinates() {
        let t = TileSet::default();
        let mut vars = VariableProvider::<Tile, Coordinate>::default();
        let a = vars.add_var(Coordinate::new(0, 0), vec![]).unwrap();
        let b = vars.add_var(Coordinate::new(2, 0), vec![]).unwrap();
        assert!(!t.check(
            vars.get_var(a).unwrap(),
            &Tile::Inside,
            vars.get_var(b).unwrap(),
            &Tile::Inside
        ));
    }

    #[test]
    fn check_related() {
        let t = TileSet::default();
        let mut vars = VariableProvider::<Tile, Coordinate>::default();
        let a = vars
            .add_var(
                Coordinate::new(0, 0),
                vec![Tile::InsideVWallOutside, Tile::Outside],
            )
            .unwrap();
        let b = vars
            .add_var(
                Coordinate::new(1, 0),
                vec![Tile::InsideVWallOutside, Tile::Outside],
            )
            .unwrap();
        assert!(t.check(
            vars.get_var(a).unwrap(),
            &Tile::Outside,
            vars.get_var(b).unwrap(),
            &Tile::Outside
        ));
    }

    #[test]
    fn check_for_non_related() {
        let t = TileSet::default();
        let mut vars = VariableProvider::<Tile, Coordinate>::default();
        let a = vars.add_var(Coordinate::new(0, 0), vec![]).unwrap();
        let b = vars.add_var(Coordinate::new(1, 0), vec![]).unwrap();
        assert!(!t.check(
            vars.get_var(a).unwrap(),
            &Tile::Outside,
            vars.get_var(b).unwrap(),
            &Tile::Inside
        ));
    }

    #[test]
    fn direction_reverse() {
        assert_eq!(Direction::Up.reverse(), Direction::Down);
        assert_eq!(Direction::Down.reverse(), Direction::Up);
        assert_eq!(Direction::Left.reverse(), Direction::Right);
        assert_eq!(Direction::Right.reverse(), Direction::Left);
    }

    #[test]
    fn coordinate_display() {
        assert_eq!(format!("{}", Coordinate::new(0, 3)), "(0, 3)".to_string());
    }

    #[test]
    fn partial_cmp_coordinate() {
        assert_eq!(
            Coordinate::new(0, 1).partial_cmp(&Coordinate::new(1, 0)),
            Some(Ordering::Less)
        );
    }

    #[test]
    fn display_tile() {
        assert_eq!("▓".to_string(), format!("{}", Tile::Inside));
    }

    #[test]
    fn ch_tile() {
        for t in Tile::iter() {
            // TODO: Bad test.
            t.ch();
        }
    }

    #[test]
    fn build_arcs() {
        let mut vars = VariableProvider::<Tile, Coordinate>::default();
        let x_lim = 3;
        let y_lim = 2;

        for x in 0..x_lim {
            for y in 0..y_lim {
                vars.add_var(Coordinate::new(x, y), vec![]).unwrap();
            }
        }

        let arcs = super::build_arcs(&vars, x_lim, y_lim);
        assert_eq!(arcs.len(), 14);
    }
}
