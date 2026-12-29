//! verdict: javac 27.0.1.1 reject h=9cd33968a67c7117 compiler.err.cant.resolve.location.args(compiler.misc.location,kindname.method)@4:12 compiler.err.no.annotation.member@7:12
@interface Range { int min() default 0; int max() default 9; }
class Holder {
    @Range(low = 1)
    //~^ J15035 undeclared-element
    void low() {}
    @Range(hashCode = 1)
    //~^ J15035 inherited-method-name
    void hash() {}
}
