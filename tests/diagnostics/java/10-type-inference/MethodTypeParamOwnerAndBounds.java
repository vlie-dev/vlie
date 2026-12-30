//! verdict: javac 27.0.1.1 reject h=2c8ceea7ffe13209 compiler.err.cant.apply.symbol(compiler.misc.incompatible.bounds,kindname.method)@35:16
// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0
import java.lang.annotation.Annotation;

interface Bound {
    int mark();
}

class A {
    int a() {
        return 1;
    }
}

class B {
    int b() {
        return 2;
    }
}

class BaseWriter {
    <A extends Annotation> A getAnnotation(Class<A> acls) {
        return null;
    }
}

class PropertyWriter extends BaseWriter {
    <A extends Annotation> A findAnnotation(Class<A> acls) {
        A ann = getAnnotation(acls);
        return ann;
    }

    <U> U unguarded(Class<U> ucls) {
        return getAnnotation(ucls);
        //~^ J10003 caller-type-param-violates-callee-bound
    }

    <T extends Bound> T wrap(T value, int depth) {
        if (depth <= 0) {
            return value;
        }
        T next = wrap(value, depth - 1);
        int m = next.mark();
        return next;
    }

    void localGenericConstructor(Bound b) {
        class Local {
            <T extends Bound> Local(T t) {
                T copy = t;
                int m = copy.mark();
            }
        }
        new Local(b);
    }
}

class Outer<T extends A> {
    void shadowedLocal() {
        class Local<T extends B> {
            T id(T t) {
                int x = t.b();
                return t;
            }
        }
        Local<B> l = new Local<B>();
        B r = l.id(new B());
    }
}
