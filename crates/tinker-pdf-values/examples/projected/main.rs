//! The facade's own leg of the parity scripts `bindings/parity` holds
//! (`docs/design/bindings-write.md`, *Parity scripts*): what each answers when
//! the facade is called with nothing between, which every surface is held to.
//!
//! `cargo xtask bindings-parity` runs it. Each script's text is written to
//! `<script>.txt` in the directory `TINKER_PDF_PARITY_OUT` names, and the
//! files a script reads are those of the checkout `TINKER_PDF_ROOT` names.

mod harness;
mod scripts;

fn main() {
    let out = harness::directory("TINKER_PDF_PARITY_OUT");
    for (name, run) in scripts::SCRIPTS {
        let mut shown = harness::Shown::default();
        run(&mut shown);
        let path = out.join(format!("{name}.txt"));
        std::fs::write(&path, shown.text()).expect("the script's text is written");
        println!("SHOWN {name}");
    }
}
