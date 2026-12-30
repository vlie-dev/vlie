//! verdict: javac 27.0.1.1 reject h=d47ddee4ec5d9a91 compiler.err.incomparable.types@10:29
class Holder<T> {
    Class<? super T> get() {
        return null;
    }
}

class Lower {
    static boolean differs(Holder<? super Integer> holder) {
        return holder.get() != String.class;
            // ^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^ J08005 super-wildcard-of-a-super-bounded-receiver
    }
}
