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
