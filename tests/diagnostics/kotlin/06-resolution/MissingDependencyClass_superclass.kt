//! tests: K06014 missing-binary-superclass
//! verdict: kotlinc 2.5.0 reject h=d1dd86f81bf1548e MISSING_DEPENDENCY_SUPERCLASS@14:1
// javac --release 17 -g:none compiled the original classes:
// package p; public class Base {}
// package p; public class Child extends Base {}
// Only Child is available on the classpath.
// ===== file: classfiles/p/Child.class =====
cafebabe0000003d000a0a000200030700040c00050006010006702f42617365
0100063c696e69743e010003282956070008010007702f4368696c6401000443
6f64650021000700020000000000010001000500060001000900000011000100
01000000052ab70001b1000000000000
// ===== file: Use.kt =====
import p.Child
class Use : Child()
//~^ K06014 missing-binary-superclass
