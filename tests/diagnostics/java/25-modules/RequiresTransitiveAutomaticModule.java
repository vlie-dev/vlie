//! verdict: javac 27.0.1.1 accept h=84a5abec063c0f69 compiler.warn.requires.transitive.automatic@8:25
// ===== file: modulepath/auto/pa/A.java =====
package pa;

public class A {}
// ===== file: m/module-info.java =====
module m {
    requires transitive auto;
    //~^ J25043 requires-transitive-automatic-module
}
