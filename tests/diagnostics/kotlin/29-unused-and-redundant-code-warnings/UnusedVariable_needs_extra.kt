//! tests: K29001 needs-extra
//! tests: K29002 needs-extra
//! tests: K29003 needs-extra
//! tests: K29004 needs-extra
//! expect: none
//! verdict: kotlinc 2.4.20 accept h=13cd37379164912e
fun unused() { val never = 1; var unread = 2; unread = 3 }
fun overwritten(): Int { var x = 1; x = 2; return x }
