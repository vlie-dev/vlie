//! verdict: javac 27.0.1.1 reject h=d97fa7e02a0df69a compiler.err.intf.expected.here@3:27 compiler.err.no.intf.expected.here@9:39 compiler.err.intf.expected.here@11:41
class Base {}
interface Invalid extends Base {}
//~^ J14009 interface-extends-class
class Use {
    void body() {
        interface Action {}
        class Concrete {}
        class WrongSuperclass extends Action {}
        //~^ J14030 local-interface-as-superclass
        class WrongInterface implements Concrete {}
        //~^ J14009 local-class-as-interface
        class Good extends Concrete implements Action {}
    }
}
