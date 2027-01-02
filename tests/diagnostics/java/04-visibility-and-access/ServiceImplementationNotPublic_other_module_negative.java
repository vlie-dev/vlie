//! tests: J04008 implementation-of-another-module
//! verdict: javac 27.0.1.1 reject h=71a9d1b51393116a compiler.err.not.def.public.cant.access@11:29
// ===== file: n/module-info.java =====
module n { exports r; }
// ===== file: n/r/Hidden.java =====
package r; class Hidden implements Runnable { public void run() {} }
// ===== file: m/module-info.java =====
// javac looks for a class of another module by its access, and finds none.
module m {
    requires n;
    provides Runnable with r.Hidden;
    //~^ J04006 implementation-of-another-module-out-of-reach
}
