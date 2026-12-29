//! verdict: javac 25.0.5 reject h=0a3d85d494717f9f compiler.err.report.access@14:19
//! kotlin-module-name: main
// ===== file: k/Box.kt =====
package k

class Box(val name: String)
// ===== file: j/Field.java =====
package j;

import k.Box;

class Field {
    String read(Box box) {
        return box.name;
        //~^ J04001 private-backing-field-of-a-kotlin-property
    }
}
