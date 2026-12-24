//! expect: none
//! verdict: kotlinc 2.4.20 reject h=46dd2d8789c043d0 ARGUMENT_TYPE_MISMATCH@3:41 ARGUMENT_TYPE_MISMATCH@3:44 ARGUMENT_TYPE_MISMATCH@3:47
fun explicitMismatch() = listOf<String>(1, 2, 3)
