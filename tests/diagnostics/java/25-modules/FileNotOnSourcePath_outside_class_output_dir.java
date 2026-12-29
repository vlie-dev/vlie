//! options: -d target/classes
//! tests: J25047 outside-class-output-dir
//! verdict: javac 27.0.1.1 reject h=fcc80bc644981dcd compiler.err.file.sb.on.source.or.patch.path.for.module@12:1
// ===== file: sourcepath/module-info.java =====
module m { }
// ===== file: target/classes/com/x/Generated.java =====
package com.x;

public class Generated {
}
// ===== file: target/classes_extra/com/x/Sibling.java =====
package com.x;
//~^ J25047 outside-class-output-dir

public class Sibling {
}
