//! verdict: javac 27.0.1.1 reject h=34b5c7d7ab9a770e compiler.err.expression.not.allowable.as.annotation.value@7:30 compiler.err.expression.not.allowable.as.annotation.value@10:18 compiler.err.expression.not.allowable.as.annotation.value@13:19
@interface Label { String value(); }
@interface Count { int value(); }
class Holder {
    static final int[] VALUES = {1};
    static int counter;
    @Label(System.getProperty("user.dir"))
    //~^ J15029 method-call
    void call() {}
    @Count(VALUES[0])
    //~^ J15029 array-access
    void element() {}
    @Count(counter++)
    //~^ J15029 increment
    void bump() {}
}
