//! expect: none
//! options: -Xreturn-value-checker=full
//! tests: K05001 unnamed-script-properties
//! verdict: kotlinc 2.4.20 accept h=274212aa13d531a5
// A script's `val _` declares no name either. kotlinc compiled the
// script alone, with `-script`.
// ===== file: Script.kts =====
val _ = 1
val _ = 2
