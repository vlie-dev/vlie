//! tests: K00016 signed-hex-overflow
//! verdict: kotlinc 2.4.20 reject h=25e9ca5e8f98dcf5 INT_LITERAL_OUT_OF_RANGE@3:16 INT_LITERAL_OUT_OF_RANGE@5:13
val suffixed = 0x8000000000000000L
//             ^^^^^^^^^^^^^^^^^^^ K00016
val plain = 0xFFFFFFFFFFFFFFFF
//          ^^^^^^^^^^^^^^^^^^ K00016
val largest = 0x7FFFFFFFFFFFFFFF
