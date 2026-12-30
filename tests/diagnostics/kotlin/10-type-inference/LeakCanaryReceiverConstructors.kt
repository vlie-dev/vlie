//! verdict: kotlinc 2.5.0 reject h=06a1816a44126de4 CANNOT_INFER_PARAMETER_TYPE@23:16
//! language-version: 2.4
//! api-version: 2.4
//! tests: K10003 contextual-generic-constructor-argument
// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

interface Tree<T>
class Grid<T>(val maxCells: Int = 0)
class Picture {
    companion object {
        fun render(tree: Tree<Long>, grid: Grid<Long>): Picture = TODO()
    }
}
class Display {
    private fun Tree<Long>.render(grid: Grid<Long> = Grid()): Picture = TODO()
    fun check(tree: Tree<Long>) {
        val direct = tree.render(Grid(maxCells = 3))
        val companion = Picture.render(tree, Grid(maxCells = 2))
    }
}
fun invalid() {
    val grid = Grid(maxCells = 3) //~ K10003
}
