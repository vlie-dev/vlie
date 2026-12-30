//! tests: J25020 supertype-type-argument
//! xlint: exports
//! verdict: javac 27.0.1.1 accept h=8bb3e52826c2a3f1 compiler.warn.leaks.not.accessible(-,kindname.class)@17:40
// ===== file: m/module-info.java =====
module m {
    exports m.api;
}
// ===== file: m/m/api/Hidden.java =====
package m.api;

class Hidden {}
// ===== file: m/m/api/Hiddens.java =====
package m.api;

import java.util.ArrayList;

public class Hiddens extends ArrayList<Hidden> {}
//~^ J25020 supertype-type-argument
