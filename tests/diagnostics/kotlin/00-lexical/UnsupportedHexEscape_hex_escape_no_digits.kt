//! verdict: kotlinc 2.4.20 reject h=e91faa79edecd60c ILLEGAL_ESCAPE@3:10 ILLEGAL_ESCAPE@4:9
//! tests: K00024 hex-escape-no-digits
val a = "\x" //~ K00024
val b = '\x' //~ K00024
