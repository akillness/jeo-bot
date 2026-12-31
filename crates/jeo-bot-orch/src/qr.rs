//! QR codes for the page and for the terminal: byte mode, error level L, versions 1 to 6.

/// Data bytes per block, error bytes per block, blocks; one line per version.
const VERSIONS: [(usize, usize, usize); 6] = [
    (19, 7, 1),
    (34, 10, 1),
    (55, 15, 1),
    (80, 20, 1),
    (108, 26, 1),
    (68, 18, 2),
];
/// Light modules around the code in the terminal.
const QUIET: i32 = 4;

/// One text of `0` and `1` (dark) per row, or `None` when `text` is longer than 134 bytes.
#[doc(hidden)]
pub fn rows(text: &str) -> Option<Vec<String>> {
    let grid = encode(text.as_bytes())?;
    let digit = |dark: &bool| if *dark { '1' } else { '0' };
    Some(
        grid.dark
            .chunks(grid.size)
            .map(|row| row.iter().map(digit).collect())
            .collect(),
    )
}

/// The rows of a code for a terminal, two of them per line. `colour`: black on white, whatever
/// the terminal looks like. Without it, the light modules are drawn; that reads well on a dark
/// terminal.
#[doc(hidden)]
pub fn terminal(rows: &[String], colour: bool) -> String {
    let size = rows.len() as i32;
    let dark = |x: i32, y: i32| {
        let row = usize::try_from(y).ok().and_then(|y| rows.get(y));
        let module = usize::try_from(x).ok().and_then(|x| row?.as_bytes().get(x));
        module == Some(&b'1')
    };
    let mut out = String::new();
    for y in (-QUIET..size + QUIET).step_by(2) {
        if colour {
            out.push_str("\x1b[38;5;16;48;5;231m");
        }
        for x in -QUIET..size + QUIET {
            out.push(match (dark(x, y) == colour, dark(x, y + 1) == colour) {
                (true, true) => '\u{2588}',
                (true, false) => '\u{2580}',
                (false, true) => '\u{2584}',
                (false, false) => ' ',
            });
        }
        if colour {
            out.push_str("\x1b[0m");
        }
        out.push('\n');
    }
    out
}

/// Multiplication in the field of 256 elements that QR codes use.
fn times(x: u8, y: u8) -> u8 {
    let mut z = 0u16;
    for i in (0..8).rev() {
        z = (z << 1) ^ ((z >> 7) * 0x11d);
        z ^= u16::from((y >> i) & 1) * u16::from(x);
    }
    z as u8
}

/// Reed-Solomon error bytes of one block.
fn error_bytes(data: &[u8], count: usize) -> Vec<u8> {
    let mut divisor = vec![0u8; count];
    divisor[count - 1] = 1;
    let mut root = 1u8;
    for _ in 0..count {
        for i in 0..count {
            divisor[i] = times(divisor[i], root) ^ divisor.get(i + 1).copied().unwrap_or(0);
        }
        root = times(root, 2);
    }
    let mut rest = vec![0u8; count];
    for byte in data {
        let factor = byte ^ rest.remove(0);
        rest.push(0);
        for (r, d) in rest.iter_mut().zip(&divisor) {
            *r ^= times(*d, factor);
        }
    }
    rest
}

struct Grid {
    size: usize,
    dark: Vec<bool>,
    /// Modules that no mask may flip.
    fixed: Vec<bool>,
}

impl Grid {
    fn set(&mut self, x: i32, y: i32, dark: bool) {
        let size = self.size as i32;
        if (0..size).contains(&x) && (0..size).contains(&y) {
            let at = (y * size + x) as usize;
            self.dark[at] = dark;
            self.fixed[at] = true;
        }
    }

    /// A dark square whose rings at the distances `light` are light.
    fn square(&mut self, cx: i32, cy: i32, radius: i32, light: &[i32]) {
        for dy in -radius..=radius {
            for dx in -radius..=radius {
                let ring = dx.abs().max(dy.abs());
                self.set(cx + dx, cy + dy, !light.contains(&ring));
            }
        }
    }

    /// The two copies of error level and mask, and the module that is always dark.
    fn format(&mut self, mask: u32) {
        let mut rest = 8 | mask;
        for _ in 0..10 {
            rest = (rest << 1) ^ ((rest >> 9) * 0x537);
        }
        let code = (((8 | mask) << 10) | rest) ^ 0x5412;
        let size = self.size as i32;
        for i in 0..15 {
            let bit = (code >> i) & 1 == 1;
            if i < 8 {
                self.set(8, if i < 6 { i } else { i + 1 }, bit);
                self.set(size - 1 - i, 8, bit);
            } else {
                self.set(if i < 9 { 7 } else { 14 - i }, 8, bit);
                self.set(8, size - 15 + i, bit);
            }
        }
        self.set(8, size - 8, true);
    }

    fn apply_mask(&mut self, mask: u32) {
        for y in 0..self.size {
            for x in 0..self.size {
                let rest = match mask {
                    0 => (x + y) % 2,
                    1 => y % 2,
                    2 => x % 3,
                    3 => (x + y) % 3,
                    4 => (x / 3 + y / 2) % 2,
                    5 => (x * y) % 2 + (x * y) % 3,
                    6 => ((x * y) % 2 + (x * y) % 3) % 2,
                    _ => ((x + y) % 2 + (x * y) % 3) % 2,
                };
                let at = y * self.size + x;
                self.dark[at] ^= rest == 0 && !self.fixed[at];
            }
        }
    }

    /// Every mask is valid; the one with the fewest long runs and blocks scans best.
    fn penalty(&self) -> u32 {
        let at = |x: usize, y: usize| self.dark[y * self.size + x];
        let mut sum = 0;
        for y in 0..self.size {
            for x in 0..self.size {
                let v = at(x, y);
                sum += u32::from(x > 3 && (1..5).all(|k| at(x - k, y) == v));
                sum += u32::from(y > 3 && (1..5).all(|k| at(x, y - k) == v));
                if x > 0 && y > 0 && [at(x - 1, y), at(x, y - 1), at(x - 1, y - 1)] == [v; 3] {
                    sum += 3;
                }
            }
        }
        sum
    }
}

fn encode(text: &[u8]) -> Option<Grid> {
    // Two bytes are taken by the mode, the length and the end mark.
    let index = VERSIONS
        .iter()
        .position(|(per_block, _, blocks)| text.len() + 2 <= per_block * blocks)?;
    let (per_block, errors, blocks) = VERSIONS[index];
    let size = 21 + 4 * index;

    // 4 bits mode, 8 bits length, the text, 4 bits end: all bytes are shifted by half a byte.
    let mut data = vec![0x40 | (text.len() >> 4) as u8];
    let mut carry = (text.len() & 15) as u8;
    for byte in text {
        data.push((carry << 4) | (byte >> 4));
        carry = byte & 15;
    }
    data.push(carry << 4);
    let missing = per_block * blocks - data.len();
    data.extend([0xec, 0x11].iter().cycle().take(missing));

    let parts: Vec<&[u8]> = data.chunks(per_block).collect();
    let codes: Vec<Vec<u8>> = parts.iter().map(|p| error_bytes(p, errors)).collect();
    let mut stream = Vec::new();
    for i in 0..per_block {
        stream.extend(parts.iter().map(|p| p[i]));
    }
    for i in 0..errors {
        stream.extend(codes.iter().map(|c| c[i]));
    }

    let mut grid = Grid {
        size,
        dark: vec![false; size * size],
        fixed: vec![false; size * size],
    };
    let side = size as i32;
    for i in 0..side {
        grid.set(6, i, i % 2 == 0);
        grid.set(i, 6, i % 2 == 0);
    }
    for (x, y) in [(3, 3), (side - 4, 3), (3, side - 4)] {
        grid.square(x, y, 4, &[2, 4]);
    }
    if index > 0 {
        grid.square(side - 7, side - 7, 2, &[1]);
    }
    // Any mask: this only reserves the place.
    grid.format(0);

    // Two columns at a time from the right, up and down in turn. Column 6 is left out.
    let mut bits = stream
        .iter()
        .flat_map(|byte| (0..8).rev().map(move |i| (byte >> i) & 1 == 1));
    let columns = (7..size).rev().step_by(2).chain([5, 3, 1]);
    for (turn, right) in columns.enumerate() {
        for step in 0..size {
            let y = if turn % 2 == 0 { size - 1 - step } else { step };
            for x in [right, right - 1] {
                let at = y * size + x;
                if !grid.fixed[at] {
                    grid.dark[at] = bits.next().unwrap_or(false);
                }
            }
        }
    }

    let score = |mask: &u32| {
        let mut tried = Grid {
            size,
            dark: grid.dark.clone(),
            fixed: grid.fixed.clone(),
        };
        tried.apply_mask(*mask);
        tried.format(*mask);
        tried.penalty()
    };
    let best = (0..8).min_by_key(score).unwrap_or(0);
    grid.apply_mask(best);
    grid.format(best);
    Some(grid)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// An independent reader: format bits, mask, order of the blocks, error bytes, text.
    fn read(rows: &[String]) -> String {
        let size = rows.len();
        let version = (size - 17) / 4;
        let grid: Vec<Vec<u32>> = rows
            .iter()
            .map(|r| r.chars().map(|c| c.to_digit(2).unwrap()).collect())
            .collect();
        assert!(grid.iter().all(|r| r.len() == size));

        let first = [
            (8, 0),
            (8, 1),
            (8, 2),
            (8, 3),
            (8, 4),
            (8, 5),
            (8, 7),
            (8, 8),
        ]
        .into_iter()
        .chain([(7, 8)])
        .chain((9..15).map(|i| (14 - i, 8)));
        let second = (0..8)
            .map(|i| (size - 1 - i, 8))
            .chain((8..15).map(|i| (8, size - 15 + i)));
        let word = |places: &mut dyn Iterator<Item = (usize, usize)>| {
            places
                .enumerate()
                .fold(0, |sum, (i, (x, y))| sum | (grid[y][x] << i))
        };
        let format = word(&mut first.into_iter());
        assert_eq!(format, word(&mut second.into_iter()), "both copies agree");
        assert_eq!(grid[size - 8][8], 1, "dark module");
        let plain = format ^ 0x5412;
        let mut rest = plain;
        for i in (10..15).rev() {
            if (rest >> i) & 1 == 1 {
                rest ^= 0x537 << (i - 10);
            }
        }
        assert_eq!(rest, 0, "the format bits are a valid code word");
        assert_eq!(plain >> 13, 1, "error level L");
        let mask = (plain >> 10) & 7;

        let is_function = |x: usize, y: usize| {
            let align = size - 7;
            x == 6
                || y == 6
                || (x < 9 && y < 9)
                || (x >= size - 8 && y < 9)
                || (x < 9 && y >= size - 8)
                || (version > 1 && x.abs_diff(align) <= 2 && y.abs_diff(align) <= 2)
        };
        let flipped = |i: usize, j: usize| match mask {
            0 => (i + j) % 2 == 0,
            1 => i % 2 == 0,
            2 => j % 3 == 0,
            3 => (i + j) % 3 == 0,
            4 => (i / 2 + j / 3) % 2 == 0,
            5 => (i * j) % 2 + (i * j) % 3 == 0,
            6 => ((i * j) % 2 + (i * j) % 3) % 2 == 0,
            _ => ((i + j) % 2 + (i * j) % 3) % 2 == 0,
        };
        let (mut bits, mut up, mut col) = (Vec::new(), true, size - 1);
        while col > 0 {
            if col == 6 {
                col = 5;
            }
            for n in 0..size {
                let row = if up { size - 1 - n } else { n };
                for x in [col, col - 1] {
                    if !is_function(x, row) {
                        bits.push(grid[row][x] ^ u32::from(flipped(row, x)));
                    }
                }
            }
            up = !up;
            col = col.saturating_sub(2);
        }
        let to_byte = |b: &[u32]| b.iter().fold(0u32, |sum, bit| sum * 2 + bit) as u8;
        let words: Vec<u8> = bits.chunks_exact(8).map(to_byte).collect();

        let (per_block, errors, blocks) = VERSIONS[version - 1];
        let mut powers = vec![1u32];
        for i in 1..255 {
            let next = powers[i - 1] << 1;
            powers.push(if next > 255 { next ^ 0x11d } else { next });
        }
        let log = |v: u8| powers.iter().position(|p| *p == u32::from(v)).unwrap();
        let product = |a: u8, b: usize| match a {
            0 => 0,
            a => powers[(log(a) + b) % 255] as u8,
        };
        let mut data = Vec::new();
        for b in 0..blocks {
            let block: Vec<u8> = (0..per_block + errors)
                .map(|i| words[i * blocks + b])
                .collect();
            for e in 0..errors {
                let syndrome = block.iter().fold(0, |sum, w| product(sum, e) ^ w);
                assert_eq!(syndrome, 0, "block {b} is a valid Reed-Solomon word");
            }
            data.extend_from_slice(&block[..per_block]);
        }
        let halves: Vec<u8> = data.iter().flat_map(|b| [b >> 4, b & 15]).collect();
        assert_eq!(halves[0], 4, "byte mode");
        let length = usize::from(halves[1] * 16 + halves[2]);
        let text = halves[3..].chunks(2).take(length);
        String::from_utf8(text.map(|h| h[0] * 16 + h[1]).collect()).unwrap()
    }

    #[test]
    fn every_length_gives_a_code_that_reads_back() {
        for length in 1..=134usize {
            let text: String = (0..length)
                .map(|i| char::from(33 + ((i * 7 + length) % 90) as u8))
                .collect();
            assert_eq!(read(&rows(&text).unwrap()), text, "{length} bytes");
        }
        let link = "https://my-mac.example.ts.net/#pair=ABCDE-FGH23";
        assert_eq!(read(&rows(link).unwrap()), link);
        assert_eq!(rows(&"x".repeat(135)), None);
    }

    /// What a camera sees of `text` in a terminal: `1` where it is dark. A block has the colour of
    /// the text, everything else that of the background.
    fn seen(text: &str, is_dark_terminal: bool) -> Vec<String> {
        const BLACK_ON_WHITE: &str = "[38;5;16;48;5;231m";
        let own = (!is_dark_terminal, is_dark_terminal);
        let (mut ink, mut paper) = own;
        let mut rows = Vec::new();
        for line in text.lines() {
            let (mut upper, mut lower) = (String::new(), String::new());
            for (i, part) in line.split('\x1b').enumerate() {
                let part = match (i, part.strip_prefix(BLACK_ON_WHITE)) {
                    (0, _) => part,
                    (_, Some(rest)) => {
                        (ink, paper) = (true, false);
                        rest
                    }
                    _ => {
                        (ink, paper) = own;
                        part.strip_prefix("[0m").unwrap()
                    }
                };
                for block in part.chars() {
                    let (up, down) = match block {
                        '\u{2588}' => (ink, ink),
                        '\u{2580}' => (ink, paper),
                        '\u{2584}' => (paper, ink),
                        ' ' => (paper, paper),
                        other => panic!("{other:?}"),
                    };
                    upper.push(if up { '1' } else { '0' });
                    lower.push(if down { '1' } else { '0' });
                }
            }
            rows.extend([upper, lower]);
        }
        rows
    }

    /// Takes the light edge away, which has to be there.
    fn inside(seen: &[String]) -> Vec<String> {
        let edge = QUIET as usize;
        let size = seen[0].len() - 2 * edge;
        // Two rows go into one line, so there is one more below.
        assert_eq!(seen.len(), size + 2 * edge + 1);
        let is_light = |row: &str| row.bytes().all(|b| b == b'0');
        let (above, rest) = seen.split_at(edge);
        let (code, below) = rest.split_at(size);
        assert!(above.iter().chain(&below[..edge]).all(|row| is_light(row)));
        let cut = code.iter().map(|row| {
            assert_eq!(row.len(), size + 2 * edge);
            assert!(is_light(&row[..edge]) && is_light(&row[edge + size..]));
            row[edge..edge + size].to_string()
        });
        cut.collect()
    }

    #[test]
    fn a_code_in_the_terminal_reads_back() {
        let link = "https://my-mac.example.ts.net/#pair=ABCDE-FGH23";
        for text in [link, "https://tailscale.com/download", &"x".repeat(134)] {
            let rows = rows(text).unwrap();
            // Black on white, whatever the terminal looks like.
            let coloured = terminal(&rows, true);
            for is_dark_terminal in [true, false] {
                let seen = seen(&coloured, is_dark_terminal);
                assert_eq!(read(&inside(&seen)), text, "dark: {is_dark_terminal}");
            }
            let plain = terminal(&rows, false);
            assert!(!plain.contains('\x1b'));
            assert_eq!(read(&inside(&seen(&plain, true))), text);
            // On a light terminal it is the negative of a code. Many phones read that too.
            let swap = |row: &String| row.replace('0', "x").replace('1', "0").replace('x', "1");
            let negative: Vec<String> = seen(&plain, false).iter().map(swap).collect();
            assert_eq!(read(&inside(&negative)), text);
        }
        assert_eq!(terminal(&rows(link).unwrap(), true).lines().count(), 19);
    }
}
