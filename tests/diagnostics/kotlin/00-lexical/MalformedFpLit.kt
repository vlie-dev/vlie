//! verdict: kotlinc 2.4.20 reject h=aacab1b909729931 ILLEGAL_UNDERSCORE@2:16 ILLEGAL_UNDERSCORE@4:17
val trailing = 1.5_
//             ^^^^ K00017
val beforeDot = 1_.5
//              ^^^^ K00017
