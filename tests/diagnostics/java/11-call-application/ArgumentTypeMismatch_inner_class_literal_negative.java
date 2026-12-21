//! tests: J11003 inner-class-literal
//! expect: none
//! verdict: javac 25.0.5 accept h=cf601ab04fe49a17
abstract class Base<M, C> {
    Base(M maker, Class<C> target) {}
}

abstract class Holder<M> extends Base<M, Holder.Inner> {
    Holder(M maker) {
        super(maker, Inner.class);
    }

    void take(Class<Holder.Inner> type) {}

    void run() {
        take(Inner.class);
        take(Holder.Inner.class);
    }

    class Inner {}
}
