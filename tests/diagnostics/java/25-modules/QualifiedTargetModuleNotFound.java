//! verdict: javac 27.0.1.1 accept h=9225cafcbb91504c compiler.warn.module.not.found@8:26 compiler.warn.module.not.found@10:16
// ===== file: m/p/A.java =====
package p;

public class A {}
// ===== file: m/module-info.java =====
module m {
    exports p to does.not.exist;
    //~^ J25034 exports-target-not-found
    opens p to nope, java.base;
    //~^ J25034 opens-target-not-found
}
