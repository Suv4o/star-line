//! Finds the numbers for which something fits best.

/// Changes `numbers` until the places that come out of them are as close to the right ones as they get near
/// there. `misses` says how far off each place is, to the right and down.
///
/// - `steps`: for each number, what a small change is.
/// - `typical`: about how large the misses of right pairs are. Much larger ones count less and less, so that
///   wrong pairs don't pull the numbers away.
/// - `pulls`: how strongly each number is held at 0. With a pull of p, a number x costs as much as a miss of
///   p x.
pub(crate) fn minimise(
    numbers: &mut [f64],
    steps: &[f64],
    typical: f64,
    pulls: &[f64],
    misses: impl Fn(&[f64]) -> Vec<[f64; 2]>,
) {
    const ROUNDS: usize = 40;
    const TRIES: usize = 8;
    let count = numbers.len();
    let relative = |miss: &[f64; 2]| (miss[0].powi(2) + miss[1].powi(2)) / typical.powi(2);
    // The Cauchy loss, which grows with the logarithm of a miss.
    let cost = |numbers: &[f64], misses: &[[f64; 2]]| {
        let held: f64 = numbers
            .iter()
            .zip(pulls)
            .map(|(number, pull)| (number * pull).powi(2))
            .sum();
        let missed: f64 = misses.iter().map(|miss| relative(miss).ln_1p()).sum();
        missed * typical.powi(2) + held
    };
    let mut now = misses(numbers);
    let mut least = cost(numbers, &now);
    let mut caution = 1e-3;
    // The method of Levenberg and Marquardt.
    for _ in 0..ROUNDS {
        // How each miss changes with each number.
        let slopes: Vec<Vec<[f64; 2]>> = (0..count)
            .map(|number| {
                let mut changed = numbers.to_vec();
                changed[number] += steps[number];
                let changed = misses(&changed);
                let both = changed.iter().zip(&now);
                both.map(|(new, old)| [new[0] - old[0], new[1] - old[1]])
                    .collect()
            })
            .collect();
        let weights: Vec<_> = now
            .iter()
            .map(|miss| 1.0 / (1.0 + relative(miss)))
            .collect();
        let product = |a: &[[f64; 2]], b: &[[f64; 2]]| -> f64 {
            let both = a.iter().zip(b).zip(&weights);
            both.map(|((a, b), weight)| weight * (a[0] * b[0] + a[1] * b[1]))
                .sum()
        };
        let mut squares: Vec<Vec<_>> = slopes
            .iter()
            .map(|a| slopes.iter().map(|b| product(a, b)).collect())
            .collect();
        let mut towards: Vec<_> = slopes.iter().map(|slope| -product(slope, &now)).collect();
        for number in 0..count {
            let pull = pulls[number].powi(2) * steps[number];
            squares[number][number] += pull * steps[number];
            towards[number] -= pull * numbers[number];
        }

        let mut better = None;
        for _ in 0..TRIES {
            let mut careful = squares.clone();
            for (number, row) in careful.iter_mut().enumerate() {
                row[number] += caution * squares[number][number].max(1e-12);
            }
            if let Some(change) = solve(careful, towards.clone()) {
                let next: Vec<_> = (0..count)
                    .map(|number| numbers[number] + change[number] * steps[number])
                    .collect();
                let misses = misses(&next);
                let cost = cost(&next, &misses);
                if cost < least {
                    better = Some((next, misses, cost));
                    caution = (caution / 10.0).max(1e-9);
                    break;
                }
            }
            caution = (caution * 10.0).max(1e-6);
        }
        let Some((next, misses, cost)) = better else {
            return;
        };
        // A thousandth of a typical miss is far less than anybody can see.
        let too_little = now.len() as f64 * (1e-3 * typical).powi(2);
        let is_done = least - cost < (1e-6 * least).max(too_little);
        numbers.copy_from_slice(&next);
        (now, least) = (misses, cost);
        if is_done {
            return;
        }
    }
}

/// The inverse of a matrix. `None` if it has none.
pub(crate) fn inverse<const N: usize>(matrix: &[[f64; N]; N]) -> Option<[[f64; N]; N]> {
    let mut inverse = [[0.0; N]; N];
    for (n, row) in inverse.iter_mut().enumerate() {
        let one = (0..N).map(|m| if m == n { 1.0 } else { 0.0 }).collect();
        row.copy_from_slice(&solve(matrix.map(|row| row.to_vec()).to_vec(), one)?);
    }
    Some(inverse)
}

/// Solves as many equations as there are unknown numbers. `None` if they have no single answer.
pub(crate) fn solve(mut rows: Vec<Vec<f64>>, mut results: Vec<f64>) -> Option<Vec<f64>> {
    let count = results.len();
    for column in 0..count {
        let size = |row: usize| rows[row][column].abs();
        let pivot = (column..count).max_by(|&a, &b| size(a).total_cmp(&size(b)))?;
        rows.swap(column, pivot);
        results.swap(column, pivot);
        let divisor = rows[column][column];
        if !(divisor.abs() > 0.0 && divisor.is_finite()) {
            return None;
        }
        let (above, below) = rows.split_at_mut(column + 1);
        let row = &above[column];
        for (place, other) in below.iter_mut().enumerate() {
            let factor = other[column] / divisor;
            for (value, from) in other.iter_mut().zip(row).skip(column) {
                *value -= factor * from;
            }
            results[column + 1 + place] -= factor * results[column];
        }
    }
    for column in (0..count).rev() {
        let known: f64 = (column + 1..count)
            .map(|i| rows[column][i] * results[i])
            .sum();
        results[column] = (results[column] - known) / rows[column][column];
    }
    results
        .iter()
        .all(|value| value.is_finite())
        .then_some(results)
}

/// Solves equations in which each unknown number only goes together with the two before it and the two after it, as in a
/// chain. `rows` has the lower half of the symmetrical table: for each number, how it goes with the one two places before
/// it, with the one before it, and with itself. All of them have to be held by something.
pub(crate) fn solve_chain(rows: &[[f64; 3]], results: &[f64]) -> Vec<f64> {
    // The Cholesky decomposition without roots.
    let mut below: Vec<[f64; 2]> = Vec::with_capacity(rows.len());
    let mut middle: Vec<f64> = Vec::with_capacity(rows.len());
    let mut solved: Vec<f64> = Vec::with_capacity(rows.len());
    for (n, &[second, first, own]) in rows.iter().enumerate() {
        let far = if n > 1 { second / middle[n - 2] } else { 0.0 };
        let near = if n > 0 {
            (first - if n > 1 { second * below[n - 1][1] } else { 0.0 }) / middle[n - 1]
        } else {
            0.0
        };
        let taken = |part: f64, away: usize| {
            if n >= away {
                part * part * middle[n - away]
            } else {
                0.0
            }
        };
        middle.push(own - taken(near, 1) - taken(far, 2));
        below.push([far, near]);
        let mut result = results[n];
        if n > 0 {
            result -= near * solved[n - 1];
        }
        if n > 1 {
            result -= far * solved[n - 2];
        }
        solved.push(result);
    }
    let count = rows.len();
    for n in 0..count {
        solved[n] /= middle[n];
    }
    for n in (0..count).rev() {
        if n + 1 < count {
            solved[n] -= below[n + 1][1] * solved[n + 1];
        }
        if n + 2 < count {
            solved[n] -= below[n + 2][0] * solved[n + 2];
        }
    }
    solved
}
