//! tests: J14038 permits-entry-listed-twice
//! verdict: javac 27.0.1.1 reject h=012bb58dad9a26e3 compiler.err.invalid.permits.clause(compiler.misc.is.duplicated,-)@3:34
sealed class Base permits Twice, Twice {}
//~^ J14038 permits-entry-listed-twice
final class Twice extends Base {}
