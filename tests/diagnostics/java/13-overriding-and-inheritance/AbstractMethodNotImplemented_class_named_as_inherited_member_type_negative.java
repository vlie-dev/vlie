//! tests: J13008 class-named-as-an-inherited-member-type
//! expect: none
//! verdict: javac 27.0.1.1 accept h=549add740ad249a6
// A member class named like a member type it inherits implements that
// type's abstract method: inside the class the simple name names the
// inherited interface (JLS 6.4.1), so the class is checked by its binary
// name, not by resolving its name, as byte-buddy's
// `WithDelegation.Substitutable` is.
public interface AbstractMethodNotImplemented_class_named_as_inherited_member_type_negative {
    void reset();

    interface Substitutable extends AbstractMethodNotImplemented_class_named_as_inherited_member_type_negative {
        AbstractMethodNotImplemented_class_named_as_inherited_member_type_negative unwrap();
    }

    abstract class AbstractBase implements AbstractMethodNotImplemented_class_named_as_inherited_member_type_negative {
        public void reset() {}
    }

    abstract class WithDelegation extends AbstractBase {
        protected static class Substitutable extends AbstractBase
                implements AbstractMethodNotImplemented_class_named_as_inherited_member_type_negative.Substitutable {
            public AbstractMethodNotImplemented_class_named_as_inherited_member_type_negative unwrap() {
                return this;
            }
        }
    }
}
