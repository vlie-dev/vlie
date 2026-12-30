//! verdict: javac 27.0.1.1 reject h=885fc9c2df407d6c compiler.err.doesnt.exist@4:11 compiler.err.doesnt.exist@6:41
// ===== file: m/module-info.java =====
module m {
    uses p.S;
//~^ J06001 service-qualifier-not-a-package
    provides java.lang.Runnable with q.r.D;
//~^ J06001 service-qualifier-not-a-package
}
