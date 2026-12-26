//! Divides a picture into sky and foreground where that costs the least. Each place costs something on the side where
//! it doesn't seem to belong, and so does the line between two neighbours on different sides, the more the more alike
//! they are. The cheapest line is a minimum cut, found with the algorithm of Boykov and Kolmogorov ("An experimental
//! comparison of min-cut/max-flow algorithms for energy minimization in vision", 2004): as much as possible flows from
//! the sky to the foreground through all neighbours, and the line runs where nothing more gets through.

use std::collections::VecDeque;

/// What is known about the places of a picture, row by row from the top left.
pub(crate) struct Costs<Side, Alone, Between> {
    pub across: usize,
    pub down: usize,
    /// Whether a place is sky, if that is known.
    pub is_sky: Side,
    /// What it costs to call a place sky about which nothing is known. Below zero, it costs that much to call it
    /// foreground.
    pub as_sky: Alone,
    /// What it costs if the line runs between two neighbours.
    pub between: Between,
}

/// The neighbours of a place. The opposite of each is as far from the end as it is from the start.
const AROUND: [[isize; 2]; 8] = [
    [-1, -1],
    [0, -1],
    [1, -1],
    [-1, 0],
    [1, 0],
    [-1, 1],
    [0, 1],
    [1, 1],
];

/// A line between two neighbours at a corner is shorter than one between two at a side.
const AT_A_CORNER: f32 = 0.7;

/// Costs are counted in whole numbers, so that adding them up in another order gives the same line.
const ONE: f32 = 65_536.0;

impl<Side, Alone, Between> Costs<Side, Alone, Between>
where
    Side: Fn(usize) -> Option<bool>,
    Alone: Fn(usize) -> f32,
    Between: Fn(usize, usize) -> f32,
{
    /// Which places are sky. Where several lines cost the same, the one with the least sky counts.
    pub fn cheapest(&self) -> Vec<bool> {
        let places = self.across * self.down;
        let sides: Vec<_> = (0..places).map(&self.is_sky).collect();
        let mut numbers = vec![NOWHERE; places];
        let open: Vec<_> = (0..places)
            .filter(|&place| sides[place].is_none())
            .collect();
        for (number, &place) in open.iter().enumerate() {
            numbers[place] = number as u32;
        }
        let nodes = open.iter().map(|&place| {
            let mut node = Node::alone(whole(-(self.as_sky)(place)));
            for (way, step) in AROUND.into_iter().enumerate() {
                let Some(other) = self.neighbour(place, step) else {
                    continue;
                };
                let shorter = if step.contains(&0) { 1.0 } else { AT_A_CORNER };
                let (first, second) = (place.min(other), place.max(other));
                let cost = whole(shorter * (self.between)(first, second));
                match sides[other] {
                    Some(true) => node.surplus += cost,
                    Some(false) => node.surplus -= cost,
                    None => (node.others[way], node.room[way]) = (numbers[other], cost),
                }
            }
            node
        });
        let mut flow = Flow::new(nodes.collect());
        flow.run();
        (sides.iter().zip(&numbers))
            .map(|(side, &number)| {
                side.unwrap_or_else(|| flow.nodes[number as usize].tree == Tree::Sky)
            })
            .collect()
    }

    fn neighbour(&self, place: usize, [right, below]: [isize; 2]) -> Option<usize> {
        let column = (place % self.across).checked_add_signed(right)?;
        let row = (place / self.across).checked_add_signed(below)?;
        (column < self.across && row < self.down).then_some(row * self.across + column)
    }
}

fn whole(cost: f32) -> i32 {
    (cost * ONE).round() as i32
}

/// Where a place has no neighbour, or one about which everything is known.
const NOWHERE: u32 = u32::MAX;

/// Everything that flows from the sky or to the foreground directly forms a tree with what it reaches from there.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Tree {
    None,
    Sky,
    Foreground,
}

/// The next place on the way to the root of a tree.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Parent {
    /// The way was cut off.
    Lost,
    Root,
    /// One of the places around it.
    Way(u8),
}

struct Node {
    /// The places around it, or [`NOWHERE`], and how much more can flow to each.
    others: [u32; 8],
    room: [i32; 8],
    /// How much more can flow here from the sky, or below 0, from here to the foreground.
    surplus: i32,
    tree: Tree,
    parent: Parent,
    /// How far the root was, and when that was counted.
    steps: u32,
    counted: u32,
}

impl Node {
    fn alone(surplus: i32) -> Self {
        Self {
            others: [NOWHERE; 8],
            room: [0; 8],
            surplus,
            tree: Tree::None,
            parent: Parent::Lost,
            steps: 0,
            counted: 0,
        }
    }
}

struct Flow {
    nodes: Vec<Node>,
    /// The places from which a tree may still grow.
    growing: VecDeque<u32>,
    /// The places that have lost their way to the root.
    lost: Vec<u32>,
    now: u32,
}

impl Flow {
    fn new(mut nodes: Vec<Node>) -> Self {
        let mut growing = VecDeque::new();
        for (number, node) in nodes.iter_mut().enumerate() {
            node.tree = match node.surplus {
                0 => continue,
                1.. => Tree::Sky,
                _ => Tree::Foreground,
            };
            (node.parent, node.steps) = (Parent::Root, 1);
            growing.push_back(number as u32);
        }
        Self {
            nodes,
            growing,
            lost: Vec::new(),
            now: 0,
        }
    }

    /// Lets flow what can.
    fn run(&mut self) {
        while let Some(&number) = self.growing.front() {
            let meeting = self.grow(number as usize);
            match meeting {
                None => {
                    self.growing.pop_front();
                }
                Some((from, way)) => {
                    self.now += 1;
                    self.push(from, way);
                    while let Some(lost) = self.lost.pop() {
                        self.find_a_way(lost as usize);
                    }
                }
            }
        }
    }

    /// The places around one, each with the way there.
    fn around(&self, number: usize) -> impl Iterator<Item = (usize, usize)> + use<> {
        let others = self.nodes[number].others.into_iter().enumerate();
        others
            .filter(|&(_, other)| other != NOWHERE)
            .map(|(way, other)| (way, other as usize))
    }

    /// How much more can flow through a tree from a place to one around it, or the other way in the foreground's.
    fn room(&self, tree: Tree, from: usize, way: usize) -> i32 {
        let node = &self.nodes[from];
        match tree {
            Tree::Foreground => self.nodes[node.others[way] as usize].room[7 - way],
            _ => node.room[way],
        }
    }

    /// Adds the places around one to its tree. If one of them is in the other tree, returns where they meet: the
    /// place on the sky's side and the way from there.
    fn grow(&mut self, number: usize) -> Option<(usize, usize)> {
        let tree = self.nodes[number].tree;
        if tree == Tree::None {
            return None;
        }
        for (way, other) in self.around(number) {
            if self.room(tree, number, way) == 0 {
                continue;
            }
            let (steps, counted) = (self.nodes[number].steps, self.nodes[number].counted);
            let node = &mut self.nodes[other];
            if node.tree == Tree::None {
                (node.tree, node.parent) = (tree, Parent::Way(7 - way as u8));
                (node.steps, node.counted) = (steps + 1, counted);
                self.growing.push_back(other as u32);
            } else if node.tree != tree {
                return Some(match tree {
                    Tree::Sky => (number, way),
                    _ => (other, 7 - way),
                });
            }
        }
        None
    }

    /// Sends as much as possible from the sky's root to the foreground's, over the place where the trees meet.
    fn push(&mut self, from: usize, way: usize) {
        let to = self.nodes[from].others[way] as usize;
        let mut most = self.nodes[from].room[way];
        for (start, tree) in [(from, Tree::Sky), (to, Tree::Foreground)] {
            let mut number = start;
            while let Parent::Way(way) = self.nodes[number].parent {
                let parent = self.nodes[number].others[way as usize] as usize;
                most = most.min(self.room(tree, parent, 7 - way as usize));
                number = parent;
            }
            most = most.min(self.nodes[number].surplus.abs());
        }
        self.nodes[from].room[way] -= most;
        self.nodes[to].room[7 - way] += most;
        for (start, tree) in [(from, Tree::Sky), (to, Tree::Foreground)] {
            let mut number = start;
            while let Parent::Way(way) = self.nodes[number].parent {
                let way = way as usize;
                let parent = self.nodes[number].others[way] as usize;
                let (giver, taker, way) = match tree {
                    Tree::Foreground => (number, parent, way),
                    _ => (parent, number, 7 - way),
                };
                self.nodes[giver].room[way] -= most;
                self.nodes[taker].room[7 - way] += most;
                if self.nodes[giver].room[way] == 0 {
                    self.lose(number);
                }
                number = parent;
            }
            self.nodes[number].surplus -= most * self.nodes[number].surplus.signum();
            if self.nodes[number].surplus == 0 {
                self.lose(number);
            }
        }
    }

    fn lose(&mut self, number: usize) {
        self.nodes[number].parent = Parent::Lost;
        self.lost.push(number as u32);
    }

    /// Finds the shortest way back to the root for a place that has lost its own. Without one, it leaves the tree.
    fn find_a_way(&mut self, number: usize) {
        let tree = self.nodes[number].tree;
        let mut best: Option<(u32, usize)> = None;
        for (way, other) in self.around(number) {
            if self.nodes[other].tree != tree || self.room(tree, other, 7 - way) == 0 {
                continue;
            }
            if let Some(steps) = self.steps_to_root(other)
                && best.is_none_or(|(fewest, _)| steps < fewest)
            {
                best = Some((steps, way));
            }
        }
        if let Some((steps, way)) = best {
            let node = &mut self.nodes[number];
            node.parent = Parent::Way(way as u8);
            (node.steps, node.counted) = (steps + 1, self.now);
            return;
        }
        for (way, other) in self.around(number) {
            if self.nodes[other].tree != tree {
                continue;
            }
            if self.room(tree, other, 7 - way) > 0 {
                self.growing.push_back(other as u32);
            }
            if self.nodes[other].parent == Parent::Way(7 - way as u8) {
                self.lose(other);
            }
        }
        self.nodes[number].tree = Tree::None;
    }

    /// How many steps it is to the root of a tree, if the way there isn't cut off.
    fn steps_to_root(&mut self, start: usize) -> Option<u32> {
        let mut steps = 0;
        let mut number = start;
        let to_root = loop {
            let node = &self.nodes[number];
            if node.counted == self.now {
                break steps + node.steps;
            }
            steps += 1;
            match node.parent {
                Parent::Lost => return None,
                Parent::Root => break steps,
                Parent::Way(way) => number = node.others[way as usize] as usize,
            }
        };
        // The next ones that ask don't have to go all the way.
        let mut left = to_root;
        let mut number = start;
        while self.nodes[number].counted != self.now {
            let node = &mut self.nodes[number];
            (node.counted, node.steps) = (self.now, left);
            let Parent::Way(way) = node.parent else { break };
            number = node.others[way as usize] as usize;
            left -= 1;
        }
        Some(to_root)
    }
}
