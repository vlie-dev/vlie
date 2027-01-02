//! tests: J15009 field-initializer-switch-local-annotation
//! tests: J15014 clashing-object-element-return
//! tests: J15015 clashing-element-with-invalid-return
//! tests: J15005 type-variable-and-local-class
//! tests: J15004 folded-negative-out-of-byte-range
//! verdict: javac 27.0.1.1 reject h=29eea4f4b6aa8486 compiler.err.invalid.annotation.member.type@12:5 compiler.err.intf.annotation.member.clash@12:10 compiler.err.invalid.annotation.member.type@15:5 compiler.err.intf.annotation.member.clash@15:12 compiler.err.prob.found.req(compiler.misc.inconvertible.types,-)@21:6 compiler.err.annotation.decl.not.allowed.here@26:14 compiler.err.prob.found.req(compiler.misc.inconvertible.types,-)@39:10 compiler.err.prob.found.req(compiler.misc.possible.loss.of.precision,-)@42:20 compiler.err.prob.found.req(compiler.misc.possible.loss.of.precision,-)@44:32
@interface ByteLimit {
    byte value();
}

@interface ClashingElements {
    void clone();
    //~^ J15014 clashing-object-element-return
    //~^^ J15015 clashing-element-with-invalid-return
    Object hashCode();
    //~^ J15014 clashing-object-element-return
    //~^^ J15015 clashing-element-with-invalid-return
}

class AnnotationEdgeChecks<T> {
    @T int onField;
    //~^ J15005 type-variable-and-local-class

    int switchInit = switch (1) {
        case 1:
            @interface InSwitch {}
            //~^ J15009 field-initializer-switch-local-annotation
            yield 1;
        default:
            yield 0;
    };

    interface Runner {
        void run(int x);
    }

    void body() {
        class LocalPlain {}
        @LocalPlain int localUse = 0;
        //~^ J15005 type-variable-and-local-class

        @ByteLimit(-129) int badLocal = 1;
        //~^ J15004 folded-negative-out-of-byte-range
        Runner r = (@ByteLimit(-129) int x) -> {};
        //~^ J15004 folded-negative-out-of-byte-range
    }
}
