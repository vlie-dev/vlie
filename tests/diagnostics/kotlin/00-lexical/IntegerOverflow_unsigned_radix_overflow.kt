//! verdict: kotlinc 2.4.20 reject h=247ec75e7b30336b INT_LITERAL_OUT_OF_RANGE@3:9 INT_LITERAL_OUT_OF_RANGE@5:9 INT_LITERAL_OUT_OF_RANGE@7:9 INT_LITERAL_OUT_OF_RANGE@9:9
//! tests: K00016 unsigned-radix-overflow
val a = 18446744073709551616uL
     // ^^^^^^^^^^^^^^^^^^^^^^ K00016
val b = 18446744073709551616u
     // ^^^^^^^^^^^^^^^^^^^^^ K00016
val c = 0x1_0000_0000_0000_0000u
     // ^^^^^^^^^^^^^^^^^^^^^^^^^ K00016
val d = 0b11111111111111111111111111111111111111111111111111111111111111111u
     // ^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^ K00016
