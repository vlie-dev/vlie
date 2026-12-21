//! verdict: javac 25.0.5 reject h=efefe8b1131c0fe1 compiler.err.improperly.formed.type.inner.raw.param@3:26
class Container<E> { class Entry<K> {} }
class C { Container.Entry<String> e; }
       // ^^^^^^^^^^^^^^^^^^^^^^^ J09008 generic-inner-of-raw-outer
