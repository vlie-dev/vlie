//! tests: J09012 inner-class-of-a-parameterized-outer
//! xlint: unchecked
//! verdict: javac 27.0.1.1 accept h=fe6f2740fd1ca20e compiler.warn.prob.found.req(compiler.misc.unchecked.cast.to.type,-)@21:51 compiler.warn.prob.found.req(compiler.misc.unchecked.cast.to.type,-)@23:71
// A cast to an inner class of a parameterized class is checked when its
// supertype, which names the enclosing class's type variable, settles that
// variable from the operand: `(U<Integer>.Sub) wip` for a `Base<Integer>`
// operand and `Sub extends Base<T>`. A `Base<?>` operand, or an inner class
// with its own variable, settles nothing (REQ-5808). rxjava's
// `(UnicastProcessor<Integer>.UnicastQueueSubscription) up.wip` is the shape.
class U<T> {
    static class Base<T> {}

    final class Sub extends Base<T> {}

    final class Other<X> extends Base<X> {}

    Base<T> wip;

    static void use(U<Integer> up, Base<Integer> b, Base<?> any) {
        U<Integer>.Sub ok = (U<Integer>.Sub) up.wip;
        U<Integer>.Sub fromAny = (U<Integer>.Sub) any;
//~^ J09012 inner-class-of-a-parameterized-outer
        U<Integer>.Other<Integer> other = (U<Integer>.Other<Integer>) b;
//~^ J09012 inner-class-of-a-parameterized-outer
    }
}
