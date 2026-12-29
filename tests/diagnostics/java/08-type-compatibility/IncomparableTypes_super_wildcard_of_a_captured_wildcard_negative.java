//! tests: J08005 super-wildcard-of-a-captured-wildcard
//! expect: none
//! verdict: javac 27.0.1.1 accept h=6304775ac16878fd
class Holder<T> {
    Class<? super T> sup;

    Class<? super T> get() {
        return sup;
    }
}

class EnumTypes {
    static Class<?> formal(Class<?> cls) {
        if (cls.getSuperclass() != Enum.class) {
            cls = cls.getSuperclass();
        }
        return cls;
    }

    static boolean method(Holder<?> holder) {
        return holder.get() != Enum.class;
    }

    static boolean field(Holder<?> holder) {
        return holder.sup != Enum.class;
    }

    static boolean bounded(Holder<? extends Number> holder) {
        return holder.sup != Integer.class && holder.get() != Integer.class;
    }
}
