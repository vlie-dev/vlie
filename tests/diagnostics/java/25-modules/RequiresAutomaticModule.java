//! xlint: requires-automatic
//! verdict: javac 27.0.1.1 accept h=5791930be978fd8e compiler.warn.requires.automatic@9:14
// ===== file: modulepath/auto/pa/A.java =====
package pa;

public class A {}
// ===== file: m/module-info.java =====
module m {
    requires auto;
    //~^ J25042 requires-automatic-module
}
