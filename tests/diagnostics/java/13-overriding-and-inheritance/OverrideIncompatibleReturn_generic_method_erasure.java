//! tests: J13004 outside-erasure-of-method-type-variable
//! verdict: javac 27.0.1.1 reject h=4fcdd7335fc9664e compiler.err.override.incompatible.ret(compiler.misc.cant.override,-)@11:11
interface Named {}
class Other {}

abstract class Base {
    abstract <T extends Named> T read();
}

abstract class Sub extends Base {
    Other read() { return null; }
//        ^^^^ J13004 outside-erasure-of-method-type-variable
}
