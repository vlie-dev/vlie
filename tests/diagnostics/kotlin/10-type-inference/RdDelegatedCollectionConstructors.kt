//! verdict: kotlinc 2.5.0 accept h=64f68b6df4b5f76e
//! expect: none
// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

package probe.rd
interface Serializer<T>
class Polymorphic<T> : Serializer<T>
class SynchronizedList<T> : ArrayList<T>()
class SynchronizedMap<K, V> : HashMap<K, V>()
class SynchronizedSet<T> : HashSet<T>()
class ViewableList<T>(val list: MutableList<T>)
class ViewableMap<K, V>(val map: MutableMap<K, V>)
class ViewableSet<T>(val set: MutableSet<T>)
class RdList<V>(val serializer: Serializer<V>, val list: ViewableList<V>) {
    constructor(serializer: Serializer<V> = Polymorphic<V>()) : this(serializer, ViewableList(SynchronizedList()))
}
class RdMap<K, V>(val key: Serializer<K>, val value: Serializer<V>, val map: ViewableMap<K, V>) {
    constructor(key: Serializer<K> = Polymorphic(), value: Serializer<V> = Polymorphic()) : this(key, value, ViewableMap(SynchronizedMap()))
}
class RdSet<T>(val serializer: Serializer<T>, val set: ViewableSet<T>) {
    constructor(serializer: Serializer<T> = Polymorphic<T>()) : this(serializer, ViewableSet(SynchronizedSet()))
}
class Context<K>
class RdPerContextMap<K,V>(val context: Context<K>, val valueFactory: (Boolean) -> V, val map: ViewableMap<K,V>) {
    constructor(context: Context<K>, valueFactory: (Boolean) -> V) : this(context, valueFactory, ViewableMap(SynchronizedMap()))
}

open class Base<T>(val value: ViewableList<T>)
class Child<T> : Base<T> {
    constructor() : super(ViewableList(SynchronizedList()))
}
class ChildString : Base<String>(ViewableList(SynchronizedList()))
