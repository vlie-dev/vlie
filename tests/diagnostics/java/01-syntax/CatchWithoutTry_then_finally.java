//! verdict: javac 27.0.1.1 reject h=456b2e33e1685fdb compiler.err.catch.without.try@4:9 compiler.err.finally.without.try@4:32
class Foo {
    void f() {
        catch (Exception e) {} finally {}
//~^ J01069 catch-followed-by-finally
//~^^ J01070 finally-after-orphaned-catch
    }
}
