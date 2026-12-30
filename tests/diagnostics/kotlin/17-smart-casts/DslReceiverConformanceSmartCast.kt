//! verdict: kotlinc 2.5.0 reject h=4b0a3fe9a01955e7 UNRESOLVED_REFERENCE@27:9
//! tests: K06004 lambda-receiver-smart-cast
// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

package probe
interface Statement {
    fun bindString(position: Int, value: String)
}
class Prepared : Statement {
    override fun bindString(position: Int, value: String) {}
    fun bindObject(position: Int, value: Any) {}
}
interface Driver {
    fun execute(binders: Statement.() -> Unit)
}
fun bind(driver: Driver, value: Any) {
    driver.execute {
        check(this is Prepared)
        bindObject(0, value)
        this.bindObject(1, value)
        bindString(2, "ok")
    }
}
fun invalid(driver: Driver, value: Any) {
    driver.execute {
        bindObject(0, value) //~ K06004 lambda-receiver-smart-cast
    }
}
