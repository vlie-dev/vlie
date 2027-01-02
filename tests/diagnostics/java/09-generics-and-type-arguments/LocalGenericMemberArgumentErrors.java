//! tests: J09004 too-many
//! tests: J09005 source-non-generic-type
//! tests: J09008 generic-inner-named-raw
//! tests: J09008 generic-inner-of-raw-outer
//! tests: J09002 static-member-class
//! varies: local generic classes and members inherit the same type-argument rules
//! verdict: javac 27.0.1.1 reject h=176d1fc460a06c78 compiler.err.wrong.number.type.args@11:90 compiler.err.wrong.number.type.args@13:14 compiler.err.type.doesnt.take.params@14:14 compiler.err.improperly.formed.type.param.missing@15:19 compiler.err.improperly.formed.type.inner.raw.param@16:21 compiler.err.cant.select.static.class.from.param.type@17:19
class Base { class Inherited<T> {} }
class Use {
    void run() {
        class Local<T> extends Base { class Member<U> {} static class Static {} Inherited<Use,Use> wrong; } //~ J09004
        class Plain {}
        Local<Use,Use> wrongLocal; //~ J09004
        Plain<Use> wrongPlain; //~ J09005
        Local<Use>.Member raw; //~ J09008
        Local.Member<Use> partial; //~ J09008
        Local<Use>.Static badStatic; //~ J09002
        Local<Use>.Member<Use> typed;
        Local.Member rawBoth;
        Local.Static goodStatic;
    }
}
