/* Pimoroni PGA2350: RP2350B, 16 MB flash, 8 MB PSRAM (QMI CS1 = GP47).
 *
 * RMK keeps its storage (keymap, Vial edits) in the LAST sectors of the flash
 * (StorageConfig::default(): start_addr 0 = "the last num_sectors sectors"),
 * so FLASH stops 64 KiB short of the end and the linker refuses an image that
 * would reach them.
 */
MEMORY {
    FLASH : ORIGIN = 0x10000000, LENGTH = 16384K - 64K
    /* SRAM0-SRAM7, striped mapping. */
    RAM : ORIGIN = 0x20000000, LENGTH = 512K
    /* SRAM8 / SRAM9, direct mapping, 4 KiB each. Not used yet. */
    SRAM4 : ORIGIN = 0x20080000, LENGTH = 4K
    SRAM5 : ORIGIN = 0x20081000, LENGTH = 4K
}

SECTIONS {
    /* ### Boot ROM info
     *
     * Goes after .vector_table, to keep it in the first 4K of flash
     * where the Boot ROM (and picotool) can find it
     */
    .start_block : ALIGN(4)
    {
        __start_block_addr = .;
        KEEP(*(.start_block));
        KEEP(*(.boot_info));
    } > FLASH

} INSERT AFTER .vector_table;

/* move .text to start /after/ the boot info */
_stext = ADDR(.start_block) + SIZEOF(.start_block);

SECTIONS {
    /* ### Picotool 'Binary Info' Entries */
    .bi_entries : ALIGN(4)
    {
        __bi_entries_start = .;
        KEEP(*(.bi_entries));
        . = ALIGN(4);
        __bi_entries_end = .;
    } > FLASH
} INSERT AFTER .text;

SECTIONS {
    /* ### Boot ROM extra info
     *
     * Goes after everything in our program, so it can contain a signature.
     */
    .end_block : ALIGN(4)
    {
        __end_block_addr = .;
        KEEP(*(.end_block));
    } > FLASH

} INSERT AFTER .uninit;

PROVIDE(start_to_end = __end_block_addr - __start_block_addr);
PROVIDE(end_to_start = __start_block_addr - __end_block_addr);
