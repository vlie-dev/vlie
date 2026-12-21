//! verdict: javac 25.0.5 reject h=5617e9b3495a1c40 compiler.err.invalid.permits.clause(compiler.misc.doesnt.extend.sealed,-)@2:27
sealed class Base permits Unrelated {} final class Unrelated {}
                       // ^^^^^^^^^ J14015 permits-non-subclass
