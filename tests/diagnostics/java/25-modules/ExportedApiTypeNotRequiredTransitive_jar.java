//! xlint: exports
//! verdict: javac 27.0.1.1 accept h=4ce6050f31b2be5d compiler.warn.leaks.not.accessible.not.required.transitive(-,kindname.class)@16:14
// ===== file: modulepath/auto/pa/A.java =====
package pa;

public class A {}
// ===== file: m/module-info.java =====
module m {
    requires auto;
    exports q;
}
// ===== file: m/q/Q.java =====
package q;

public class Q {
    public pa.A get() {
        //~^ J25023 jar-module
        return null;
    }
}
