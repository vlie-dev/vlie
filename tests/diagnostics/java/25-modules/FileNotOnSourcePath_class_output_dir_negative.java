//! options: -d target/classes
//! tests: J25047 file-under-class-output-dir
//! expect: none
//! verdict: javac 25.0.5 accept h=ea65249c192324ab
// ===== file: sourcepath/module-info.java =====
module m { }
// ===== file: target/classes/com/x/Generated.java =====
package com.x;

public class Generated {
}
