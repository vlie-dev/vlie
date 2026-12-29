//! verdict: javac 27.0.1.1 reject h=9fb576936d542903 compiler.err.annotation.value.must.be.class.literal@5:11 compiler.err.annotation.value.must.be.class.literal@8:11
@interface Kind { Class<?> value(); }
class Holder {
    static final Class<?> TYPE = Object.class;
    @Kind(TYPE)
    //~^ J15030 class-typed-field
    void field() {}
    @Kind((Holder.class))
    //~^ J15030 parenthesized-class-literal
    void parenthesized() {}
}
