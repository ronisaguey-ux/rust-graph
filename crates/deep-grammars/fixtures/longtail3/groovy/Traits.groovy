trait Named {
    String name() {
        return 'item'
    }
}

class Item implements Named {
    int count = 1
}

def item = new Item()
println item.name()
