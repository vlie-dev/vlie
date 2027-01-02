//! tests: J23004 local-subclass-after-superclass
//! verdict: javac 27.0.1.1 reject h=86654e633b443916 compiler.err.except.already.caught@9:9
class LocalCatches {
    void f() {
        class Base extends RuntimeException {}
        class Child extends Base {}
        try {}
        catch (Base e) {}
        catch (Child e) {}
//~^ J23004 local-subclass-after-superclass
    }
}
