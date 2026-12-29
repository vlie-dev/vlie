//! tests: J08023 return-types-not-substitutable
//! verdict: javac 27.0.1.1 reject h=e738e904da2055b4 compiler.err.types.incompatible(compiler.misc.incompatible.diff.ret,-)@13:5 compiler.err.prob.found.req(compiler.misc.incompatible.descs.in.functional.intf,-)@16:17
// javac also rejects `Both` itself for inheriting the two methods.
class Targets {
    interface Counter {
        Integer count(String s);
    }

    interface Namer {
        String count(String s);
    }

    interface Both extends Counter, Namer { }
//~^ J13027 interface-inherits-incompatible-returns

    Both both = s -> null;
//~^ J08023 return-types-not-substitutable
}
