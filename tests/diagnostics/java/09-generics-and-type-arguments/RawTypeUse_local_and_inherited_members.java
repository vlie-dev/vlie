//! tests: J09010 generic-type-named-without-arguments
//! varies: local generic classes, local member classes, and inherited member types
//! xlint: rawtypes
//! verdict: javac 27.0.1.1 accept h=318b547f8206d8b0 compiler.warn.raw.class.use@9:9 compiler.warn.raw.class.use@11:14 compiler.warn.raw.class.use@17:27 compiler.warn.raw.class.use@18:13
class Box<T> { class Member {} }
class Use {
    void local() {
        class Local<T> { class Member {} static class Static {} }
        Local raw; //~ J09010
        Local<Use> typed;
        Local.Member rawMember; //~ J09010
        Local<Use>.Member typedMember;
        Local.Static staticMember;
        Class<Local> literal;
    }
    void inherited() {
        class Raw extends Box { //~ J09010
            Member rawMember; //~ J09010
        }
        class Typed extends Box<Use> {
            Member typedMember;
        }
        class Box {} Box shadow;
    }
}
