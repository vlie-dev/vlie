//! tests: J20005 checked-before-the-value
//! verdict: javac 27.0.1.1 reject h=a45a624eb78c97ea compiler.err.prob.found.req(compiler.misc.unexpected.ret.val,-)@8:16 compiler.err.dot.class.expected@8:19 compiler.err.prob.found.req(compiler.misc.unexpected.ret.val,-)@14:19 compiler.err.dot.class.expected@14:21 compiler.err.prob.found.req(compiler.misc.unexpected.ret.val,-)@20:22 compiler.err.dot.class.expected@20:24 compiler.err.prob.found.req(compiler.misc.unexpected.ret.val,-)@26:16 compiler.err.unexpected.type@31:21 compiler.err.dot.class.expected@31:24 compiler.err.unexpected.type@37:14 compiler.err.dot.class.expected@37:17 compiler.err.switch.expression.empty@46:22
// javac checks that a `void` method returns no value before it attributes the
// value, so its error comes first at the value's position. Every other
// context attributes the value first, and the value's own error stays.
class Main {
    void type() {
        return int;
//~^ J20005
//~^^ J01089
    }

    void primitiveArrayType() {
        return int[];
//~^ J20005
//~^^ J01089
    }

    void arrayType() {
        return String[];
//~^ J20005
//~^^ J01089
    }

    void emptySwitch(int value) {
        return switch (value) { };
//~^ J20005
    }

    void initializer() {
        int value = int;
//~^ J08006
//~^^ J01089
    }

    void argument() {
        take(int);
//~^ J08006
//~^^ J01089
    }

    void take(int value) {
    }

    void emptySwitchInitializer(int value) {
        int result = switch (value) { };
//~^ J22016
    }
}
