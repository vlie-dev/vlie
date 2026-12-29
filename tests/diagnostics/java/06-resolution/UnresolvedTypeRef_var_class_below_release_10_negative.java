//! tests: J06007 var-names-a-declared-class-below-release-10
//! release: 8
//! compilation: J33005 J33006 J33007
//! verdict: javac 27.0.1.1 accept h=fef6cc00946e4dee compiler.warn.option.obsolete.source@0:0 compiler.warn.option.obsolete.suppression@0:0 compiler.warn.option.obsolete.target@0:0 compiler.warn.restricted.type.not.allowed@7:7 compiler.warn.restricted.type.not.allowed@13:17 compiler.warn.restricted.type.not.allowed@15:13 compiler.warn.restricted.type.not.allowed@17:13 compiler.warn.restricted.type.not.allowed@19:13 compiler.warn.restricted.type.not.allowed@21:15 compiler.warn.restricted.type.not.allowed@23:18 compiler.warn.restricted.type.not.allowed@25:18
import java.util.List;

class var implements AutoCloseable {
//~^ J27015 type-declared-with-restricted-name
    public void close() {}
}

class Locals {
    void f(List<var> all) throws Exception {
    //~^ J27015 restricted-name-as-a-type
        var made = new var();
        //~^ J27015 restricted-name-as-a-type
        var none = null;
        //~^ J27015 restricted-name-as-a-type
        var unset;
        //~^ J27015 restricted-name-as-a-type
        var[] array = {made};
        //~^ J27015 restricted-name-as-a-type
        for (var each : all) {}
        //~^ J27015 restricted-name-as-a-type
        try (var resource = new var()) {}
        //~^ J27015 restricted-name-as-a-type
    }
}
