/* inventory.c - bounded in-memory catalog and transaction journal. */
#include <assert.h>
#include <stdbool.h>
#include <stdint.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <inttypes.h>

#define SKU_CAP 24u
#define CATALOG_CAP 64u
#define MAX_QUANTITY UINT32_C(1000000)
#define ARRAY_LEN(a) (sizeof(a) / sizeof((a)[0]))

typedef enum {
    STOCK_OK, STOCK_MISSING, STOCK_FULL, STOCK_RANGE, STOCK_DUPLICATE
} StockResult;

typedef enum { ADJUST_RECEIPT, ADJUST_SALE, ADJUST_RETURN } AdjustmentKind;

typedef struct {
    char sku[SKU_CAP];
    uint32_t quantity;
    uint64_t revision;
    bool active;
} Product;

typedef struct {
    const char *sku;
    AdjustmentKind kind;
    int32_t delta;
} Adjustment;

typedef struct {
    Product items[CATALOG_CAP];
    size_t count;
    uint64_t revision;
} Catalog;

typedef bool (*ProductPredicate)(const Product *, void *);

static const char *stock_result_text(StockResult result) {
    switch (result) {
    case STOCK_OK: return "ok";
    case STOCK_MISSING: return "missing sku";
    case STOCK_FULL: return "catalog full";
    case STOCK_RANGE: return "quantity out of range";
    case STOCK_DUPLICATE: return "duplicate sku";
    }
    return "unknown";
}

static Product *find_product(Catalog *catalog, const char *sku) {
    if (catalog == NULL || sku == NULL) return NULL;
    for (size_t index = 0; index < catalog->count; ++index) {
        Product *product = &catalog->items[index];
        if (strcmp(product->sku, sku) == 0) return product;
    }
    return NULL;
}

static StockResult register_product(Catalog *catalog, const char *sku, uint32_t quantity) {
    if (sku == NULL || strlen(sku) >= SKU_CAP || quantity > MAX_QUANTITY) {
        return STOCK_RANGE;
    }
    if (find_product(catalog, sku) != NULL) return STOCK_DUPLICATE;
    if (catalog->count == ARRAY_LEN(catalog->items)) return STOCK_FULL;
    Product *product = &catalog->items[catalog->count++];
    *product = (Product){ .quantity = quantity, .revision = ++catalog->revision,
                          .active = true };
    (void)snprintf(product->sku, sizeof(product->sku), "%s", sku);
    return STOCK_OK;
}

static StockResult apply_adjustment(Catalog *catalog, const Adjustment *adjustment) {
    Product *product = find_product(catalog, adjustment->sku);
    if (product == NULL || !product->active) return STOCK_MISSING;
    int64_t delta = adjustment->delta;
    if (adjustment->kind == ADJUST_SALE && delta > 0) delta = -delta;
    const int64_t quantity = (int64_t)product->quantity + delta;
    if (quantity < 0 || quantity > MAX_QUANTITY) return STOCK_RANGE;
    product->quantity = (uint32_t)quantity;
    product->revision = ++catalog->revision;
    return STOCK_OK;
}

/* Roll the whole batch back if any item fails validation or stock checks. */
static StockResult apply_batch(Catalog *catalog, const Adjustment *changes, size_t count) {
    Catalog snapshot = *catalog;
    for (size_t index = 0; index < count; ++index) {
        StockResult result = apply_adjustment(catalog, &changes[index]);
        if (result != STOCK_OK) {
            *catalog = snapshot;
            return result;
        }
    }
    return STOCK_OK;
}

static size_t select_products(const Catalog *catalog, ProductPredicate predicate,
                              void *context, const Product **output, size_t capacity) {
    size_t written = 0;
    for (size_t index = 0; index < catalog->count; ++index) {
        const Product *product = &catalog->items[index];
        if (!predicate(product, context)) continue;
        if (written == capacity) break;
        output[written++] = product;
    }
    return written;
}

static bool low_stock(const Product *product, void *context) {
    const uint32_t threshold = *(const uint32_t *)context;
    return product->active && product->quantity < threshold;
}

static void print_report(const Catalog *catalog) {
    uint32_t threshold = 20;
    const Product *matches[CATALOG_CAP];
    size_t count = select_products(catalog, low_stock, &threshold, matches, ARRAY_LEN(matches));
    printf("revision=%" PRIu64 ", low_stock=%zu\n", catalog->revision, count);
    for (size_t index = 0; index < count; ++index) {
        const Product *product = matches[index];
        printf("  %-23s %" PRIu32 " units\n", product->sku, product->quantity);
    }
}

int main(void) {
    Catalog catalog = {0};
    assert(register_product(&catalog, "A-850", 30) == STOCK_OK);
    assert(register_product(&catalog, "B-24", 8) == STOCK_OK);
    const Adjustment batch[] = {
        { .sku = "A-850", .kind = ADJUST_SALE, .delta = 17 },
        { .sku = "B-24", .kind = ADJUST_RECEIPT, .delta = 25 },
    };
    StockResult result = apply_batch(&catalog, batch, ARRAY_LEN(batch));
    if (result != STOCK_OK) {
        fprintf(stderr, "batch rejected: %s\n", stock_result_text(result));
        return EXIT_FAILURE;
    }
    print_report(&catalog);
    return EXIT_SUCCESS;
}
