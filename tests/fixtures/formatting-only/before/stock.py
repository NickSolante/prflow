def restock(items):
    for item in items:
        item.count += 1
        save(item)

def spread(items):
    return max( items )-min( items )
