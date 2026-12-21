@interface A {}

class C {
    Class<?> primitive = int @A [].class;
    Class<?> reference = C @A [].class;
    Object factory = int @A []::new;
}
