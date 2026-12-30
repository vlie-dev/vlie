//! verdict: javac 27.0.1.1 reject h=f8c22a0a9d13ceab compiler.err.annotation.value.not.allowable.type@4:12 compiler.err.annotation.value.not.allowable.type@7:12 compiler.err.new.not.allowed.in.annotation@7:16
@interface Count { int value(); }
class Holder {
    @Count({1})
    //~^ J15034 braces-for-non-array-element
    void braces() {}
    @Count(new int[] { 1 })
    //~^ J15034 array-creation-for-non-array-element
    //~^^ J15033 array-creation-for-non-array-element
    void created() {}
}
