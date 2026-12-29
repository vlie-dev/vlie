//! verdict: javac 27.0.1.1 reject h=dbdd42c3242eb86c compiler.err.invalid.permits.clause(compiler.misc.doesnt.extend.sealed,-)@2:27
sealed class Base permits Unrelated {} final class Unrelated {}
                       // ^^^^^^^^^ J14040 permits-non-subclass
