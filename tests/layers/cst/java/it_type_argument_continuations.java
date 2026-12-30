//! cst: full
class TypeArguments {
    Object call = this.<Box<String>>value();
    Object ref1 = Box<Box<String>>::new;
    Object ref2 = Box<Box<Box<String>>>::new;
    Object array = Box<?>[]::new;
    Object contextual = var<String>::new;
}
