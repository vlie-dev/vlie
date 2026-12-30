//! verdict: javac 27.0.1.1 reject h=aa9547b2369ba43c compiler.err.prob.found.req(compiler.misc.inconvertible.types,-)@3:12
@interface Flag { boolean on(); }
@Flag(on = 1) class C {}
        // ^ J15004 integral-for-boolean-element
