//! verdict: kotlinc 2.4.20 accept h=e12e2c5425baf007
//! tests: K04004 private-in-own-file
//! expect: none
private class Hidden

private fun make(): Hidden = Hidden()
