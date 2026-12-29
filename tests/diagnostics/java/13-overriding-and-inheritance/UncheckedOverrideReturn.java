//! tests: J13018 raw-return-for-parameterized
//! tests: J13018 raw-subclass-return
//! tests: J13018 non-generic-override-of-generic-method
//! tests: J13018 class-type-variable-for-method-type-variable
//! tests: J13018 inherited-unchecked-override
//! xlint: unchecked
//! verdict: javac 27.0.1.1 accept h=26fc7639f48b7363 compiler.warn.override.unchecked.ret(compiler.misc.unchecked.implement,-)@21:16 compiler.warn.override.unchecked.ret(compiler.misc.unchecked.implement,-)@23:19 compiler.warn.override.unchecked.ret(compiler.misc.unchecked.implement,-)@25:19 compiler.warn.override.unchecked.ret(compiler.misc.unchecked.implement,-)@30:14 compiler.warn.override.unchecked.ret(compiler.misc.unchecked.implement,-)@34:10
class Box<T> {}
class SubBox<T> extends Box<T> {}
interface Named {}
class Person implements Named {}

interface Source {
    Box<String> box();
    Box<Integer> sub();
    <T extends Named> T read();
}

@SuppressWarnings("rawtypes")
abstract class Raw implements Source {
    public Box box() { return null; }
//             ^^^ J13018 raw-return-for-parameterized
    public SubBox sub() { return null; }
//                ^^^ J13018 raw-subclass-return
    public Person read() { return null; }
//                ^^^^ J13018 non-generic-override-of-generic-method
}

abstract class Context<N extends Named> implements Source {
    public N read() { return null; }
//           ^^^^ J13018 class-type-variable-for-method-type-variable
}

abstract class InheritsRead extends Context<Person> {}
//       ^^^^^ J13018 inherited-unchecked-override
