//! tests: J13008 class-named-as-an-inherited-member-type
//! verdict: javac 27.0.1.1 reject h=cf0eae04071f2dcf compiler.err.does.not.override.abstract@12:16
// A member class named like a member type it inherits is still checked
// itself: one that leaves the interface's method unimplemented is
// reported at its own name.
public interface AbstractMethodNotImplemented_class_named_as_inherited_member_type {
    interface Substitutable {
        void unwrap();
    }

    abstract class WithDelegation {
        static class Substitutable implements AbstractMethodNotImplemented_class_named_as_inherited_member_type.Substitutable {
        //~^ J13008 class-named-as-an-inherited-member-type
        }
    }
}
