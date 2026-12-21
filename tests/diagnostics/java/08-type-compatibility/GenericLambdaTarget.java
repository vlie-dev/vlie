//! tests: J08024 generic-method
//! verdict: javac 25.0.5 reject h=81416a0ee1952a45 compiler.err.prob.found.req(compiler.misc.invalid.generic.lambda.target,-)@8:23
class Targets {
    interface Identity {
        <T> T apply(T t);
    }

    Identity lambda = x -> x;
//~^ J08024 generic-method
}
