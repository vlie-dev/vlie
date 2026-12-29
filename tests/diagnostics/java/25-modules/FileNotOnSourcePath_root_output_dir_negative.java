//! options: -d .
//! tests: J25047 file-under-root-class-output-dir
//! expect: none
//! verdict: javac 27.0.1.1 accept h=8c41a72471d79487
// ===== file: sourcepath/module-info.java =====
module m { }
// ===== file: com/x/Generated.java =====
package com.x;

public class Generated {
}
