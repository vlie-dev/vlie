//! tests: K00016 unsigned-decimal-and-hex-overflow
//! verdict: kotlinc 2.4.20 reject h=98d01a352c49fdf5 INT_LITERAL_OUT_OF_RANGE@3:15 INT_LITERAL_OUT_OF_RANGE@5:11
val decimal = 18446744073709551616uL
//            ^^^^^^^^^^^^^^^^^^^^^^ K00016
val hex = 0x10000000000000000u
//        ^^^^^^^^^^^^^^^^^^^^ K00016
