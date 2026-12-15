#include <stdlib.h>

struct queue {
    int *items;
    unsigned long len;
    unsigned long cap;
};

static int grow(struct queue *q)
{
    unsigned long cap = q->cap ? q->cap * 2 : 8;
    int *items = realloc(q->items, cap * sizeof(int));
    if (!items) {
        return -1;
    }
    q->items = items;
    q->cap = cap;
    return 0;
}

int queue_push(struct queue *q, int value)
{
    if (q->len == q->cap && grow(q) != 0) {
        return -1;
    }
    q->items[q->len++] = value;
    return 0;
}
