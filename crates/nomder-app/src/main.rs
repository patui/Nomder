#![forbid(unsafe_code)]
mod app;
mod ui;
mod workspace;

fn main() {
    app::run();
}

#[cfg(test)]
mod tests;

#[cfg(test)]
mod menu_tests;

#[cfg(test)]
mod feature_tests;
