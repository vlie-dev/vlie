//! tests: J06007 body-class-signature-types-in-scope
//! expect: none
//! verdict: javac 27.0.1.1 accept h=66e1f7b145eba37d
// The signatures of a local and an anonymous class see every scope around
// them (JLS 6.3, 6.4.1): the member's own type parameters, the class's own
// type parameters and member types, declared and inherited, a local class
// declared earlier in the block, the enclosing method's and class's type
// parameters, and the file's imports, its package and `java.lang`.
import java.io.IOException;
import java.util.List;

class Base {
    static class Inherited {}
}

interface Callback {
    class Token {}

    Token call(Token t) throws Exception;
}

class Scopes<C> {
    <M> void method(M m) {
        class Earlier {}
        class Local<L extends Comparable<L>> extends Base {
            class Member {}

            Local<L> self;
            Scopes<C> outer;

            <K> Local(K k) {}

            <T extends Comparable<T>> T methodParameter(T t) {
                return t;
            }

            M enclosingMethodParameter(M m) {
                return m;
            }

            C enclosingClassParameter(C c) {
                return c;
            }

            L ownParameter(L l) {
                return l;
            }

            Earlier earlierSibling(Earlier e) {
                return e;
            }

            Member memberType(Member m) {
                return m;
            }

            Inherited inheritedMemberType(Inherited i) {
                return i;
            }

            List<String> imported() throws IOException {
                return null;
            }

            String javaLang(Integer i) throws IllegalStateException {
                return null;
            }
        }

        Callback anonymous = new Callback() {
            class Own {}

            M fromMethod;
            Earlier earlier;
            Own own;

            @Override
            public Token call(Token t) throws Exception {
                return t;
            }

            <A extends Base> A generic(A a, Base.Inherited i) {
                return a;
            }
        };
    }

    Runnable field = new Runnable() {
        C value;

        @Override
        public void run() {}
    };

    static <S> void nested() {
        Runnable r = () -> {
            class InLambda<I> {
                class Deeper {
                    S fromMethod;
                    I fromClass;
                    InLambda<I> outer;
                    Later laterTopLevel;
                }

                <V> void generic() {
                    class InGeneric {
                        V fromGeneric;
                        S fromMethod;
                        Deeper member;
                    }
                }
            }
        };
    }

    <G> Scopes(G g) {
        class InConstructor {
            G fromConstructor;
            C fromClass;
        }
    }
}

class Later {}
