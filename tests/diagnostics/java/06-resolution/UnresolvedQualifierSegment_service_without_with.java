//! verdict: javac 25.0.5 reject h=9991bdd54427f05e compiler.err.doesnt.exist@4:15 compiler.err.expected.str@4:17
// ===== file: m/module-info.java =====
module m {
    provides p.C;
//~^ J06001 service-qualifier-not-a-package
//~^^ J01006 provides-without-with
}
