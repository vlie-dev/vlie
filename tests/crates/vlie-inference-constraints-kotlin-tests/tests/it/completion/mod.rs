// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! How much of a call is completed: what each completion mode fixes, and
//! which mode a nested call is completed in.

mod calculation;
mod modes;

use crate::capture::Types;
use vlie_type_model::{Type, TypeArg};

const CLASSES: &str = "
    open class Animal
    class Cat : Animal()
    class Dog : Animal()
    class Other
    class Box<T>
    class Producer<out T>
    class Consumer<in T>
    class Pair<out A, out B>
    interface Reads<E>
    interface Dogs : Reads<Dog>
";

fn pair<'db>(types: Types<'db>, first: Type<'db>, second: Type<'db>) -> Type<'db> {
    let args = [first, second].map(TypeArg::Invariant);
    types.applied(types.id("Pair"), args)
}
