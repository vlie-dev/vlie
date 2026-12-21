class F { void f() { synchronized (lock) { x(); } } final Object lock = new Object(); void x() {} }
