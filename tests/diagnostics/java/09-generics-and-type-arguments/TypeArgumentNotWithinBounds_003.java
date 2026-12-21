//! verdict: javac 25.0.5 reject h=1f71280b7c07cac7 compiler.err.not.within.bounds@7:32
class GrandParent {}
class Parent extends GrandParent {}
class Child extends Parent {}
class Other {}
class Box<T extends GrandParent> {}
class C { Box<Child> deep; Box<Other> bad; }
                            // ^^^^^ J09003 class-bound
