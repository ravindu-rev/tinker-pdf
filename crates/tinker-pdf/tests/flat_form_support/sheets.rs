//! The four sheets: what is on each, and which of it is to be filled in.

use super::{Construction, Kind, Op, Rect, Script, Sheet, BALLOT, HEIGHT, LIGHT, TINT, WIDTH};

const LEFT: f64 = 36.0;
const RIGHT: f64 = WIDTH - 36.0;

impl Sheet {
    /// Boxes and combs, by themselves and beside each other.
    pub(super) fn boxes_and_combs(&mut self) {
        let em = self.em;
        let mut y = self.title();

        // A text before each of three boxes, close to it, far from it, and with a colon.
        for row in 0..3 {
            let (high, label) = (self.vary(15.0, 22.0), self.next_field());
            let foot = y - high;
            let shown = if row == 2 {
                self.colon(&label)
            } else {
                label.clone()
            };
            let end = self.print(LEFT, foot + (high - em) / 2.0, &shown);
            let gap = if row == 1 {
                self.vary(4.0, 14.0)
            } else {
                self.vary(0.3, 1.8)
            };
            let from = end + gap * em;
            let to = from + self.vary(110.0, 220.0);
            self.place(Kind::Text, (from, foot, to, y), Some(&label));
            y = foot - self.vary(7.0, 14.0);
        }

        // A text over two lines before a box, the second in line with the first at its
        // beginning or at its end.
        let (high, second) = (2.6 * em + self.vary(4.0, 10.0), self.next_field());
        let first = self.begun(100.0);
        let foot = y - high;
        let line = foot + high / 2.0;
        let end = self.print(LEFT, line + 0.075 * em, &first);
        let x = if self.vary(0.0, 1.0) < 0.5 {
            LEFT
        } else {
            end - self.wide(&second, em)
        };
        self.print(x, line - 1.075 * em, &second);
        let from = end + self.vary(0.5, 3.0) * em;
        let rect = (from, foot, from + 190.0, y);
        let label = self.together(&first, &second);
        self.place(Kind::Text, rect, Some(&label));
        y = foot - self.vary(8.0, 12.0);

        // Two on one line, a unit after the second.
        let (high, a, b) = (self.vary(15.0, 20.0), self.next_field(), self.next_field());
        let foot = y - high;
        let text = foot + (high - em) / 2.0;
        let end = self.print(LEFT, text, &a) + 0.5 * em;
        self.place(Kind::Text, (end, foot, end + 90.0, y), Some(&a));
        let end = self.print(end + 90.0 + 2.5 * em, text, &b) + 0.5 * em;
        self.place(Kind::Text, (end, foot, end + 70.0, y), Some(&b));
        let unit = self.words.units[0];
        self.print(end + 70.0 + 0.5 * em, text, unit);
        y = foot - self.vary(8.0, 12.0);

        // A text over each of three.
        let (high, gap) = (self.vary(15.0, 22.0), self.vary(0.1, 0.8) * em);
        let foot = y - em - gap - high;
        for column in 0..3 {
            let label = self.next_field();
            let from = LEFT + 165.0 * f64::from(column);
            let rect = (from, foot, from + 150.0, foot + high);
            let x = if column == 1 {
                // In the middle of its box.
                from + 75.0 - self.wide(&label, em) / 2.0
            } else {
                from
            };
            self.print(x, y - em, &label);
            self.place(Kind::Text, rect, Some(&label));
        }
        y = foot - self.vary(8.0, 14.0);

        // Boxes side by side with a small caption in each.
        let small = 0.7 * em;
        let high = small + 3.0 + self.vary(14.0, 20.0);
        for rect in self
            .cells(LEFT, y, &[140.0, 180.0, 130.0], &[high])
            .concat()
        {
            let label = self.next_field();
            self.ops.push(Op::Box(rect));
            let caption = rect.3 - 2.0 - small;
            self.print_at(rect.0 + 3.0, caption, small, &label);
            self.placed(Kind::Text, (rect.0, rect.1, rect.2, caption), Some(&label));
        }
        y -= high + self.vary(12.0, 16.0);

        // What is asked for at the beginning of its box, and a sign there.
        let high = self.vary(16.0, 20.0);
        let foot = y - high;
        let text = foot + (high - em) / 2.0;
        let label = self.next_field();
        self.ops.push(Op::Box((LEFT, foot, LEFT + 210.0, y)));
        let asked = self.colon(&label);
        let end = self.print(LEFT + 3.0, text, &asked);
        self.placed(Kind::Text, (end, foot, LEFT + 210.0, y), Some(&label));
        let label = self.next_field();
        let end = self.print(LEFT + 225.0, text, &label) + 0.8 * em;
        self.ops.push(Op::Box((end, foot, end + 100.0, y)));
        let sign = self.print(end + 3.0, text, "$");
        self.placed(Kind::Text, (sign, foot, end + 100.0, y), Some(&label));
        y = foot - self.vary(8.0, 12.0);

        // Cells side by side, and with a gap between them under their text.
        let (wide, high) = (self.vary(11.0, 16.0), self.vary(14.0, 19.0));
        let label = self.next_field();
        let end = self.print(LEFT, y - high + (high - em) / 2.0, &label) + em;
        self.comb((end, y), (wide, high), self.weight, 8, &label);
        y -= high + self.vary(8.0, 12.0);

        let label = self.next_field();
        self.print(LEFT, y - em, &label);
        y -= em + self.vary(0.2, 0.7) * em;
        let gap = (self.vary(2.0, 4.0) + self.weight).min(0.5 * wide);
        self.comb((LEFT, y), (wide, high), gap, 10, &label);
        y -= high + self.vary(8.0, 12.0);

        // A date: the cells for its day, its month and its year, each a comb.
        let label = self.next_field();
        let mut x = self.print(LEFT, y - high + (high - em) / 2.0, &label) + em;
        for cells in [2, 2, 4] {
            self.comb((x, y), (wide, high), self.weight, cells, &label);
            x += f64::from(cells) * (wide + self.weight) + self.vary(4.0, 6.0);
        }
        y -= high + self.vary(8.0, 12.0);

        // A box with ticks on its foot, and a line with ticks on it.
        for open in [false, true] {
            let (cells, tick) = (9, self.vary(3.0, 7.0));
            let label = self.next_field();
            let foot = y - high;
            let from = self.print(LEFT, foot + (high - em) / 2.0, &label) + em;
            let to = from + f64::from(cells) * wide;
            let rect = (from, foot, to, y);
            if !open {
                self.place(Kind::Comb(cells), rect, Some(&label));
            }
            for n in 0..=cells {
                let x = from + f64::from(n) * wide;
                if open || (n > 0 && n < cells) {
                    let weight = self.line_weight();
                    self.ops.push(Op::Line((x, foot), (x, foot + tick), weight));
                }
            }
            if open {
                let half = self.line_weight() / 2.0;
                self.line(from - half, to + half, foot);
                let rect = (from, foot + half, to, y);
                self.written(Kind::Comb(cells), rect, Some(&label));
            }
            y = foot - self.vary(8.0, 12.0) - if open { 0.0 } else { 0.4 * em };
        }

        // A large one under its text.
        let label = self.next_field();
        self.print(LEFT, y - em, &label);
        y -= em + self.vary(0.2, 0.9) * em;
        let high = self.vary(45.0, 60.0);
        self.place(Kind::Text, (LEFT, y - high, RIGHT, y), Some(&label));
        self.ceilings();
    }

    /// Lines to write on and squares to tick.
    pub(super) fn lines_and_squares(&mut self) {
        let em = self.em;
        let mut y = self.title();
        // The characters that draw lines are of the scripts that run along them.
        let typed = self.script != Script::DownThePage;

        // A text before a line, before two on one line, and before a row of low lines and
        // of dots.
        for row in 0..5 {
            y -= self.vary(1.9, 2.4) * em;
            let label = self.next_field();
            let end = self.print(LEFT, y, &label);
            // Where a line stands beside its text, about as low as its baseline.
            let line = y + self.vary(0.0, 0.25) * em;
            match row {
                0 | 1 => {
                    let from = end + self.vary(0.2, 1.2) * em;
                    let to = from + self.vary(120.0, 260.0);
                    self.writing(from, to, line, Some(&label));
                    if row == 1 {
                        // Its answer goes on over a line that begins under it.
                        let step = self.vary(1.7, 2.3) * em;
                        y -= step;
                        self.writing(LEFT, to, line - step, Some(&label));
                    }
                }
                2 => {
                    let from = end + 0.5 * em;
                    self.writing(from, from + 110.0, line, Some(&label));
                    let label = self.next_field();
                    let asked = self.colon(&label);
                    let end = self.print(from + 110.0 + 1.5 * em, y, &asked);
                    let from = end + 0.4 * em;
                    self.writing(from, from + 100.0, line, Some(&label));
                }
                _ if typed => {
                    let (sign, top) = if row == 3 { ("_", 0.125) } else { (".", 0.3) };
                    let from = end + 0.5 * em;
                    let to = self.print(from, y, &sign.repeat(30));
                    let rect = (from, y + top * em, to, 0.0);
                    self.written(Kind::Text, rect, Some(&label));
                }
                _ => {
                    let from = end + 0.5 * em;
                    self.writing(from, from + 140.0, line, Some(&label));
                }
            }
        }

        // A text on the beginning of its line.
        y -= self.vary(2.0, 2.6) * em;
        let label = self.next_field();
        let asked = self.colon(&label);
        let stands = y + self.vary(-0.1, 0.15) * em;
        let end = self.print(LEFT, stands, &asked);
        let half = self.line_weight() / 2.0;
        self.line(LEFT, LEFT + 300.0, y - half);
        self.written(Kind::Text, (end, y, LEFT + 300.0, 0.0), Some(&label));

        // Two lines side by side with a caption under each, as for signatures.
        y -= self.vary(2.8, 3.4) * em;
        let small = 0.8 * em;
        let gap = self.vary(0.05, 0.4) * em;
        for (column, middle) in [false, true].into_iter().enumerate() {
            let label = self.next_field();
            let from = LEFT + 230.0 * column as f64;
            let to = from + 190.0;
            self.writing(from, to, y, Some(&label));
            let x = if middle {
                (from + to - self.wide(&label, small)) / 2.0
            } else {
                from
            };
            self.print_at(x, y - self.line_weight() - gap - small, small, &label);
        }
        y -= gap + small;

        // A question over a line, and one over three.
        for lines in [1, 3] {
            let question = self.next_question();
            y -= self.vary(1.9, 2.3) * em;
            self.print(LEFT, y, &question);
            let step = self.vary(1.5, 1.9) * em;
            for _ in 0..lines {
                y -= step;
                self.writing(LEFT, LEFT + 330.0, y, Some(&question));
            }
        }

        // The parts of a date with a stroke between them, and a line named by what follows.
        y -= self.vary(2.1, 2.5) * em;
        let label = self.next_field();
        let asked = self.colon(&label);
        let mut x = self.print(LEFT, y, &asked) + 0.5 * em;
        for part in 0..3 {
            let long = if part == 2 { 3.2 } else { 1.9 } * em;
            self.writing(x, x + long, y + 0.1 * em, Some(&label));
            x += long + 0.2 * em;
            if part < 2 {
                x = self.print(x, y, "/") + 0.2 * em;
            }
        }
        let unit = self.words.units[1];
        let from = LEFT + 330.0;
        self.writing(from, from + 70.0, y + 0.1 * em, Some(unit));
        self.print(from + 70.0 + 0.4 * em, y, unit);

        // Short lines in a row, drawn and typed.
        y -= self.vary(2.1, 2.5) * em;
        let label = self.next_field();
        let from = self.print(LEFT, y, &label) + em;
        let (long, gap) = (self.vary(9.0, 13.0), self.vary(3.0, 6.0));
        for n in 0..7 {
            let x = from + f64::from(n) * (long + gap);
            self.line(x, x + long, y);
        }
        let half = self.line_weight() / 2.0;
        let to = from + 7.0 * (long + gap) - gap / 2.0;
        let rect = (from - gap / 2.0, y + half, to, 0.0);
        self.written(Kind::Comb(7), rect, Some(&label));
        if typed {
            let label = self.next_field();
            let from = self.print(LEFT + 270.0, y, &label) + em;
            self.print(from, y, "_ _ _ _ _ _");
            let rect = (from - em / 4.0, y + 0.125 * em, from + 5.75 * em, 0.0);
            self.written(Kind::Comb(6), rect, Some(&label));
        }

        // Squares with their texts after them, one of which goes on over a second line.
        let side = self.vary(7.0, 10.0);
        let top = y - 1.2 * em;
        let mut left = top;
        for row in 0..3 {
            left -= 1.6 * em;
            let first = self.next_option();
            let label = if row == 1 {
                // The word that did not fit.
                let second = self.next_field();
                let long = format!("{first} {}", self.cut(0, 170.0));
                self.print(LEFT + side + 0.6 * em, left, &long);
                left -= 1.15 * em;
                self.print(LEFT + side + 0.6 * em, left, &second);
                left += 1.15 * em;
                self.together(&long, &second)
            } else {
                self.print(LEFT + side + 0.6 * em, left, &first);
                first
            };
            self.square(LEFT, left, side, &label);
            if row == 1 {
                left -= 1.15 * em;
            }
        }

        // Rows of them under a heading for each, with no lines between.
        let mut under = top - 1.6 * em;
        let heads: Vec<String> = (0..3).map(|_| self.next_option()).collect();
        let column = |n: usize| LEFT + 345.0 + 62.0 * n as f64;
        for (n, head) in heads.iter().enumerate() {
            let x = column(n) - self.wide(head, em) / 2.0;
            self.print(x, under, head);
        }
        for _ in 0..2 {
            under -= 1.8 * em;
            let item = self.next_item();
            self.print(LEFT + 255.0, under, &item);
            for (n, head) in heads.iter().enumerate() {
                let label = format!("{item} {head}");
                self.square(column(n) - side / 2.0, under, side, &label);
            }
        }

        // A question before its answers, each after its square, and answers each before it.
        y = left.min(under) - 2.2 * em;
        let question = self.next_question();
        let mut x = self.print(LEFT, y, &question) + 1.5 * em;
        for n in 0..3 {
            let answer = self.next_option();
            let label = format!("{question} {answer}");
            if n == 2 && typed {
                // Drawn as a character.
                self.print(x, y, &BALLOT.to_string());
                let half = 0.9 * em * 5.0 / 12.0;
                let (cx, cy) = (x + 0.45 * em, y + 0.55 * em);
                let rect = (cx - half, cy - half, cx + half, cy + half);
                self.placed(Kind::Check, rect, Some(&label));
                x += 0.9 * em;
            } else {
                self.square(x, y, side, &label);
                x += side;
            }
            x = self.print(x + 0.5 * em, y, &answer) + 1.5 * em;
        }
        y -= 2.2 * em;
        x = LEFT;
        for _ in 0..3 {
            let answer = self.next_option();
            x = self.print(x, y, &answer) + 0.6 * em;
            self.square(x, y, side, &answer);
            x += side + 1.6 * em;
        }

        // Texts and lines that take turns down the page: texts over their lines, and
        // captions further under theirs than one by itself is known at.
        y -= 0.8 * em;
        let mut over = y;
        for _ in 0..2 {
            let label = self.next_field();
            over -= 1.2 * em;
            self.print(LEFT, over, &label);
            over -= self.vary(1.5, 1.7) * em;
            self.writing(LEFT, LEFT + 190.0, over, Some(&label));
        }
        let mut under = y - 0.6 * em;
        for _ in 0..2 {
            let label = self.next_field();
            under -= 1.3 * em;
            self.writing(LEFT + 260.0, LEFT + 450.0, under, Some(&label));
            under -= 1.7 * em;
            self.print(LEFT + 260.0, under, &label);
        }
        self.ceilings();
    }

    /// Boxes side by side that hold what goes in their neighbours.
    pub(super) fn grids(&mut self) {
        let em = self.em;
        let mut y = self.title();
        let right = LEFT + 265.0;
        let row = em + self.vary(5.0, 9.0);

        // What is asked for, and an empty box after it.
        let mut foot = y;
        for cells in self.cells(LEFT, y, &[105.0, 130.0], &[row; 4]) {
            let label = self.next_field();
            self.cell_text(cells[0], &label);
            self.place(Kind::Text, cells[1], Some(&label));
            foot = cells[0].1;
        }
        // Headings, and empty boxes under each.
        let heads: Vec<String> = (0..3).map(|_| self.next_field()).collect();
        let widths: Vec<f64> = heads.iter().map(|head| self.holding(head, 55.0)).collect();
        let rows = self.cells(right, y, &widths, &[row; 4]);
        for (n, cells) in rows.into_iter().enumerate() {
            for (cell, head) in cells.into_iter().zip(&heads) {
                if n == 0 {
                    self.cell_text(cell, head);
                } else {
                    self.place(Kind::Text, cell, Some(head));
                }
            }
        }
        y = foot - self.vary(14.0, 18.0);

        // Two such pairs in a row.
        for cells in self.cells(LEFT, y, &[95.0, 140.0, 95.0, 140.0], &[row; 2]) {
            for pair in cells.chunks(2) {
                let label = self.next_field();
                self.cell_text(pair[0], &label);
                self.place(Kind::Text, pair[1], Some(&label));
            }
            foot = cells[0].1;
        }
        y = foot - self.vary(14.0, 18.0);

        // An order form: goods and prices, and how many are wanted.
        let widths = [80.0, self.holding("12.50", 55.0), 80.0];
        let rows = self.cells(LEFT, y, &widths, &[row; 4]);
        let mut wanted = String::new();
        for (n, cells) in rows.into_iter().enumerate() {
            if n == 0 {
                let (what, price) = (self.next_field(), self.next_field());
                self.cell_text(cells[0], &what);
                self.cell_text(cells[1], &price);
                wanted = self.next_field();
                self.cell_text(cells[2], &wanted);
                continue;
            }
            let what = self.next_item();
            self.cell_text(cells[0], &what);
            self.cell_text(cells[1], &format!("{n}2.50"));
            self.place(Kind::Text, cells[2], Some(&format!("{what} {wanted}")));
            foot = cells[0].1;
        }
        // Statements to agree with or not: a square under each heading.
        let side = row.min(20.0);
        let (yes, no) = (self.next_option(), self.next_option());
        // Or one in the middle of each box, where a light ground can show it.
        let within = self.vary(0.0, 1.0) < 0.5 && self.construction != Construction::Ground;
        let wide = self.holding(&yes, side).max(self.holding(&no, side));
        let rows = self.cells(right, y, &[130.0, wide, wide], &[row; 4]);
        for (n, cells) in rows.into_iter().enumerate() {
            if n == 0 {
                self.ops.push(Op::Box(cells[0]));
                self.cell_text(cells[1], &yes);
                self.cell_text(cells[2], &no);
                continue;
            }
            let statement = self.next_field();
            self.cell_text(cells[0], &statement);
            for (cell, head) in cells.into_iter().skip(1).zip([&yes, &no]) {
                let (w, h) = (cell.2 - cell.0, cell.3 - cell.1);
                let square = w.max(h) <= 24.0 && (w - h).abs() <= 0.25 * w.max(h);
                let kind = if square { Kind::Check } else { Kind::Text };
                let label = format!("{statement} {head}");
                if within {
                    let side = 0.75 * em;
                    let (x, foot) = ((cell.0 + cell.2 - side) / 2.0, (cell.1 + cell.3 - em) / 2.0);
                    self.ops.push(Op::Box(cell));
                    self.square(x, foot, side, &label);
                } else {
                    self.place(kind, cell, Some(&label));
                }
            }
        }
        y = foot - self.vary(14.0, 18.0);

        // Every box with its own caption.
        let small = 0.7 * em;
        let high = small + 3.0 + self.vary(13.0, 17.0);
        for cell in self
            .cells(LEFT, y, &[150.0, 150.0, 160.0], &[high; 2])
            .concat()
        {
            let label = self.next_field();
            self.ops.push(Op::Box(cell));
            let caption = cell.3 - 2.0 - small;
            self.print_at(cell.0 + 3.0, caption, small, &label);
            self.placed(Kind::Text, (cell.0, cell.1, cell.2, caption), Some(&label));
            foot = cell.1;
        }
        y = foot - self.vary(14.0, 18.0);

        // Rows of texts and empty rows that take turns.
        let mut labels: Vec<String> = Vec::new();
        for (n, cells) in self
            .cells(LEFT, y, &[115.0, 115.0], &[row; 4])
            .into_iter()
            .enumerate()
        {
            for (at, cell) in cells.into_iter().enumerate() {
                if n % 2 == 0 {
                    let label = self.next_field();
                    self.cell_text(cell, &label);
                    labels.push(label);
                } else {
                    let label = labels[labels.len() - 2 + at].clone();
                    self.place(Kind::Text, cell, Some(&label));
                }
                foot = cell.1;
            }
        }
        // A heading over two empty columns each.
        let heads = self.cells(right, y, &[110.0, 110.0], &[row]).concat();
        let half = (110.0 - self.weight) / 2.0;
        let under = y - row - self.weight;
        let rows = self.cells(right, under, &[half; 4], &[row; 2]);
        let mut labels: Vec<String> = Vec::new();
        for cell in heads {
            let label = self.next_field();
            self.cell_text(cell, &label);
            labels.push(label);
        }
        for cells in rows {
            for (at, cell) in cells.into_iter().enumerate() {
                self.place(Kind::Text, cell, Some(&labels[at / 2].clone()));
            }
        }
        y = foot - self.vary(30.0, 40.0);

        // Boxes that nothing names.
        for cell in self.cells(LEFT, y, &[90.0, 120.0], &[row; 2]).concat() {
            self.place(Kind::Text, cell, None);
        }
    }

    /// What is no place, and three that are.
    pub(super) fn no_places(&mut self) {
        let em = self.em;
        let mut y = self.title();
        let right = LEFT + 265.0;
        let row = em + self.vary(5.0, 8.0);
        for n in 0..3 {
            let label = self.next_field();
            let foot = y - 17.0;
            let end = self.print(LEFT, foot + (17.0 - em) / 2.0, &label) + em;
            if n < 2 {
                self.place(Kind::Text, (end, foot, end + 150.0, y), Some(&label));
            } else {
                self.writing(end, end + 150.0, foot + 3.0, Some(&label));
            }
            // Beside them, places that have a field.
            let taken = (right + 130.0, foot, RIGHT, y);
            self.ops.push(Op::Taken(taken));
            self.trap("a place with a field", taken);
            y = foot - self.vary(9.0, 12.0);
        }
        y -= 6.0;

        // A table with a price missing here and there, one with section heads, and a
        // timetable.
        let heads: Vec<String> = (0..3).map(|_| self.next_field()).collect();
        let widths: Vec<f64> = heads.iter().map(|head| self.holding(head, 65.0)).collect();
        let rows = self.cells(LEFT, y, &widths, &[row; 5]);
        for (n, cells) in rows.iter().enumerate() {
            for (at, (cell, head)) in cells.iter().zip(&heads).enumerate() {
                if n == 0 {
                    self.cell_text(*cell, head);
                } else if at == 0 {
                    let item = self.next_item();
                    self.cell_text(*cell, &item);
                } else if n == at + 1 {
                    self.ops.push(Op::Box(*cell));
                } else {
                    self.cell_text(*cell, &format!("{at}{n}.80"));
                }
            }
        }
        self.trap("a table with values missing", around(&rows));
        let mut foot = rows[4][0].1;
        let rows = self.cells(right, y, &[90.0, 60.0, 60.0], &[row; 5]);
        for (n, cells) in rows.iter().enumerate() {
            let section = n == 0 || n == 3;
            let first = if section {
                self.next_field()
            } else {
                self.next_item()
            };
            self.cell_text(cells[0], &first);
            for cell in cells.iter().skip(1) {
                if section {
                    self.ops.push(Op::Box(*cell));
                } else {
                    self.cell_text(*cell, &format!("{n}40"));
                }
            }
        }
        self.trap("a table with section heads", around(&rows));
        y = foot - self.vary(14.0, 18.0);

        let hour = self.holding("12.15", 45.0);
        let rows = self.cells(LEFT, y, &[hour, 60.0, 60.0, 60.0], &[row; 5]);
        for (n, cells) in rows.iter().enumerate() {
            for (at, cell) in cells.iter().enumerate() {
                if n == 0 && at == 0 || n > 0 && at > 0 && (n + at) % 3 == 0 {
                    self.ops.push(Op::Box(*cell));
                } else if at == 0 {
                    self.cell_text(*cell, &format!("{}.15", 8 + n));
                } else {
                    let text = self.next_item();
                    self.cell_text(*cell, &text);
                }
            }
        }
        self.trap("a timetable", around(&rows));
        foot = rows[4][0].1;
        // A table that has rules under its head and at its foot alone.
        let mut line = y - em;
        for n in 0..5 {
            for at in 0..3 {
                let text = if n == 0 || at == 0 {
                    self.next_item()
                } else {
                    format!("{n}{at}.10")
                };
                self.print(right + 75.0 * f64::from(at), line, &text);
            }
            if n == 0 || n == 4 {
                self.line(right, right + 215.0, line - 0.35 * em);
            }
            line -= 1.5 * em;
        }
        self.trap("a table with rules", (right, line, right + 215.0, y));
        y = foot.min(line) - self.vary(8.0, 12.0);

        // Headings over a line across the page, with prose under it.
        for n in 1..3 {
            let title = self.words.titles[n].to_owned();
            let top = y;
            y -= 1.2 * em;
            self.print_at(LEFT, y, 1.2 * em, &title);
            y -= self.vary(0.2, 0.5) * em;
            self.line(LEFT, RIGHT, y);
            self.trap("a heading's rule", (LEFT, y - 1.0, RIGHT, top));
            y -= 1.4 * em;
            self.prose(LEFT, y, 2 * n);
            y -= 0.8 * em;
        }
        // A line half as wide between two paragraphs.
        y -= 0.5 * em;
        self.line(LEFT, LEFT + 240.0, y);
        self.trap("a separator", (LEFT, y - 1.0, LEFT + 240.0, y + em));
        y -= 2.2 * em;
        self.prose(LEFT, y, 4);
        // Words with a line under them.
        let text = self.words.titles[3].to_owned();
        let end = self.print(right, y, &text);
        self.line(right, end, y + 0.05 * em);
        self.trap("an underlined word", (right, y - 1.0, end, y + em));
        y -= 1.4 * em;

        // A frame with a title and what it is about, and a notice.
        let frame = (LEFT, y - 5.2 * em, LEFT + 245.0, y);
        self.ops.push(Op::Box(frame));
        let title = self.words.titles[4].to_owned();
        self.print(LEFT + 6.0, y - 1.5 * em, &title);
        for n in 0..2 {
            self.prose(LEFT + 6.0, y - (3.0 + 1.3 * f64::from(n)) * em, n as usize);
        }
        self.trap("a frame", frame);
        let notice = (right + 10.0, y - 3.4 * em, RIGHT, y);
        self.ops.push(Op::Box(notice));
        for n in 0..2 {
            let x = right + 16.0;
            self.prose_of(x, y - (1.6 + 1.2 * f64::from(n)) * em, 2 + n as usize, 20);
        }
        self.trap("a notice", notice);
        y -= 5.2 * em + self.vary(8.0, 12.0);

        // A list of contents with dots.
        let top = y;
        if self.script != Script::DownThePage {
            for n in 0..3 {
                y -= 1.3 * em;
                let entry = self.next_item();
                let end = self.print(LEFT, y, &entry) + 0.5 * em;
                let page = format!("{}", 7 + 6 * n);
                let from = LEFT + 210.0 - self.wide(&page, em);
                let dots = ((from - end) / (0.5 * em)) as usize - 1;
                self.print(from - (dots as f64 + 0.5) * 0.5 * em, y, &".".repeat(dots));
                self.print(from, y, &page);
            }
            self.trap("a contents list", (LEFT, y, LEFT + 210.0, top));
        } else {
            y -= 3.9 * em;
        }

        // A chart, and what its colours stand for.
        let (x, base) = (right + 20.0, top - 3.9 * em);
        let colours = [[0.55, 0.75, 0.9], [0.95, 0.8, 0.5], [0.7, 0.85, 0.6]];
        self.line(x, x + 90.0, base);
        let weight = self.line_weight();
        self.ops.push(Op::Line((x, base), (x, top), weight));
        self.print_at(x - em, base - 0.3 * em, 0.8 * em, "0");
        for (n, share) in [0.5, 0.9, 0.3].into_iter().enumerate() {
            let from = x + 10.0 + 26.0 * n as f64;
            let high = share * (top - base);
            let bar = (from, base + weight / 2.0, from + 16.0, base + high);
            self.ops.push(Op::Fill(bar, colours[n]));
            self.print_at(from + 3.0, base - em, 0.8 * em, &format!("{}", 4 + n));
        }
        self.trap("a chart", (x, base, x + 90.0, top));
        let keys = x + 100.0;
        for (n, colour) in colours.into_iter().enumerate() {
            let foot = top - (1.0 + 1.3 * n as f64) * em;
            let key = (keys, foot + 1.0, keys + em - 2.0, foot + em - 1.0);
            self.ops.push(Op::Fill(key, colour));
            let what = self.next_item();
            self.print(keys + 1.3 * em, foot, &what);
        }
        self.trap("a chart's keys", (keys, base, keys + em, top));
        // A picture, in a frame and by itself, and a curve.
        let picture = (x + 180.0, base, x + 210.0, top);
        self.ops.push(Op::Box(picture));
        let (x0, y0, x1, y1) = picture;
        self.ops
            .push(Op::Image((x0 + 3.0, y0 + 3.0, x1 - 3.0, y1 - 3.0)));
        self.ops.push(Op::Curve([
            (x1 + 6.0, y0),
            (x1 + 8.0, y1),
            (x1 + 14.0, y0),
            (x1 + 20.0, y1),
        ]));
        self.trap("a picture", (x0, y0, x1 + 20.0, y1));
        y -= em + self.vary(8.0, 12.0);

        // A panel that nothing names, and boxes that are not to be seen.
        let panel = (LEFT, y - 22.0, LEFT + 90.0, y);
        self.ops.push(Op::Fill(panel, [0.95, 0.93, 0.8]));
        self.trap("a panel", panel);
        let hidden = (LEFT + 110.0, y - 22.0, LEFT + 180.0, y);
        self.ops.push(Op::Hidden(hidden));
        self.trap("a hidden box", hidden);
        let clipped = (LEFT + 190.0, y - 22.0, LEFT + 250.0, y);
        self.ops.push(Op::Clipped(clipped));
        self.trap("a box cut away", clipped);
        // Colours to choose from, side by side.
        for (n, colour) in colours.into_iter().enumerate() {
            let from = LEFT + 275.0 + 32.0 * n as f64;
            let sample = (from, y - 22.0, from + 30.0, y);
            self.ops.push(Op::Fill(sample, colour));
            self.trap("a sample of a colour", sample);
        }
        let unseen = (LEFT + 390.0, y - 22.0, LEFT + 480.0, y);
        let under = if matches!(self.ops.first(), Some(Op::Fill(_, TINT))) {
            TINT
        } else {
            LIGHT
        };
        self.ops.push(Op::Fill(unseen, under));
        self.trap("a box that cannot be seen", unseen);
        // Past the edge of the page.
        let outside = (WIDTH + 3.0, y - 22.0, WIDTH + 28.0, y);
        self.ops.push(Op::Box(outside));
        self.trap("a box off the page", outside);
        self.ceilings();
    }

    /// A title across the head of the sheet; what follows begins where this says.
    fn title(&mut self) -> f64 {
        let size = 1.5 * self.em;
        let title = self.words.titles[0].to_owned();
        let y = HEIGHT - 30.0 - size;
        self.print_at(LEFT, y, size, &title);
        y - self.vary(1.0, 1.5) * self.em
    }

    /// A line of prose.
    fn prose(&mut self, x: f64, y: f64, n: usize) {
        self.prose_of(x, y, n, usize::MAX);
    }

    /// The beginning of one, of `most` characters.
    fn prose_of(&mut self, x: f64, y: f64, n: usize, most: usize) {
        let text: String = self.words.prose[n % 6].chars().take(most).collect();
        self.print(x, y, text.trim());
    }

    /// The first line of a text that goes on: a field's, and as much prose after it as `wide`
    /// has room for.
    fn begun(&mut self, wide: f64) -> String {
        let first = self.next_field();
        format!("{first} {}", self.cut(3, wide))
    }

    /// What two lines of one text say together: a script that has no spaces has none where a
    /// line ends.
    fn together(&self, first: &str, second: &str) -> String {
        match self.script {
            Script::DownThePage => format!("{first}{second}"),
            _ => format!("{first} {second}"),
        }
    }

    /// As much of a line of prose as `wide` has room for, no word of it cut.
    fn cut(&self, n: usize, wide: f64) -> String {
        let fits = |text: &str| self.wide(text, self.em) <= wide;
        let prose = self.words.prose[n % 6];
        let words = prose.match_indices(' ').map(|(at, _)| &prose[..at]);
        let words = words.chain([prose]).rfind(|text| fits(text));
        // A script without spaces breaks its lines anywhere.
        let mut ends = prose.char_indices().map(|(at, _)| &prose[..at]);
        words
            .or_else(|| ends.rfind(|text| fits(text)))
            .unwrap_or_default()
            .to_owned()
    }

    /// How wide a box is that holds `text`, `least` or more.
    fn holding(&self, text: &str, least: f64) -> f64 {
        (self.wide(text, self.em) + 7.0).max(least)
    }

    /// The insides of boxes side by side from `x` on and from `top` down, one line's weight
    /// between them.
    fn cells(&self, x: f64, top: f64, widths: &[f64], heights: &[f64]) -> Vec<Vec<Rect>> {
        let mut out = Vec::new();
        let mut y1 = top;
        for high in heights {
            let mut row = Vec::new();
            let mut x0 = x;
            for wide in widths {
                row.push((x0, y1 - high, x0 + wide, y1));
                x0 += wide + self.weight;
            }
            out.push(row);
            y1 -= high + self.weight;
        }
        out
    }

    /// A box with a text in it.
    fn cell_text(&mut self, r: Rect, text: &str) {
        self.ops.push(Op::Box(r));
        let foot = (r.1 + r.3 - self.em) / 2.0;
        self.print(r.0 + 3.0, foot, text);
    }

    /// Cells for a character each, `wide` and `high`, `gap` apart, the first from `x` on and
    /// all of them from `top` down.
    fn comb(
        &mut self,
        (x, top): (f64, f64),
        (wide, high): (f64, f64),
        gap: f64,
        cells: u32,
        label: &str,
    ) {
        for n in 0..cells {
            let from = x + f64::from(n) * (wide + gap);
            self.ops.push(Op::Box((from, top - high, from + wide, top)));
        }
        let to = x + f64::from(cells) * (wide + gap) - gap / 2.0;
        let rect = (x - gap / 2.0, top - high, to, top);
        self.placed(Kind::Comb(cells), rect, Some(label));
    }

    /// A square to tick on the line of a text whose em box's foot is `foot`.
    fn square(&mut self, x: f64, foot: f64, side: f64, label: &str) {
        let y = foot + (self.em - side) / 2.0;
        self.place(Kind::Check, (x, y, x + side, y + side), Some(label));
    }

    /// Says of each line that is written on what is printed over it.
    fn ceilings(&mut self) {
        let boxes: Vec<Rect> = self
            .ops
            .iter()
            .filter_map(|op| match op {
                Op::Box(r) | Op::Taken(r) => Some(*r),
                Op::Line(a, b, weight) => {
                    let half = weight / 2.0;
                    Some((a.0, a.1.min(b.1) - half, b.0, a.1.max(b.1) + half))
                }
                Op::Text(x, y, size, text) => Some((*x, *y, x + self.wide(text, *size), y + size)),
                _ => None,
            })
            .collect();
        for place in &mut self.places {
            let Some(under) = &mut place.under else {
                continue;
            };
            let r = place.rect;
            let over = boxes
                .iter()
                .filter(|b| b.0 < r.2 - 0.5 && b.2 > r.0 + 0.5 && b.1 >= r.1 + 0.5 * self.em);
            *under = over.map(|b| b.1).fold(HEIGHT, f64::min);
        }
    }
}

/// The box round a table's.
fn around(rows: &[Vec<Rect>]) -> Rect {
    let all = rows.iter().flatten().copied();
    all.reduce(|a, b| (a.0.min(b.0), a.1.min(b.1), a.2.max(b.2), a.3.max(b.3)))
        .expect("a table has cells")
}
