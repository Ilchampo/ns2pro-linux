//! Stateful interpretation of typed HID items

use crate::{GlobalItem, GlobalTag, Item, LocalItem, LocalTag, Usage, item::SHORT_ITEM_WIDTHS};

/// Global values persist across main items and can be saved with Push
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct GlobalState {
    pub usage_page: Option<u32>,

    pub logical_minimum: Option<i32>,
    /// Decoded as signed only when the logical minimum is negative.
    pub logical_maximum: Option<i64>,

    pub physical_minimum: Option<i32>,
    /// Decoded as signed only when the physical minimum is negative.
    pub physical_maximum: Option<i64>,

    pub unit_exponent: Option<i32>,
    pub unit: Option<u32>,

    pub report_size: Option<u32>,
    pub report_id: Option<u8>,
    pub report_count: Option<u32>,
}

/// Local values describe only the next main item and are then cleared
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct LocalState {
    pub usages: Vec<Usage>,
    pub usage_minimum: Option<Usage>,
    pub usage_maximum: Option<Usage>,
}

#[derive(Debug, thiserror::Error, PartialEq, Eq)]
pub enum SemanticError {
    #[error("global Pop has no matching Push")]
    GlobalStackUnderflow,

    #[error("Report ID must be in the range 1..=255")]
    InvalidReportId,

    #[error("short item has {width} payload bytes, expected 0, 1, 2 or 4")]
    InvalidShortItemWidth { width: usize },
}

/// Applies HID's global and local scoping rules
///
/// Field emission and collection construction belong to the following parser
/// sections, so this builder deliberately stops at state application
#[derive(Debug, Default)]
pub struct DescriptorBuilder {
    global: GlobalState,
    global_stack: Vec<GlobalState>,
    local: LocalState,
}

impl DescriptorBuilder {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn global(&self) -> &GlobalState {
        &self.global
    }

    pub fn local(&self) -> &LocalState {
        &self.local
    }

    /// Apply one typed item. Reserved and long items leave state unchanged.
    ///
    /// A short item with a payload other than 0, 1, 2 or 4 bytes returns
    /// [`SemanticError::InvalidShortItemWidth`] before any state changes.
    pub fn apply(&mut self, item: Item<'_>) -> Result<(), SemanticError> {
        validate_short_item_width(&item)?;

        match item {
            Item::Global(item) => self.apply_global(item),
            Item::Local(item) => {
                self.apply_local(item);
                Ok(())
            }
            Item::Main(_) => {
                // Every main item consumes the local state, including an
                // unfamiliar main tag that this parser cannot interpret yet
                self.local = LocalState::default();
                Ok(())
            }
            Item::Reserved(_) | Item::Long(_) => Ok(()),
        }
    }

    fn apply_global(&mut self, item: GlobalItem<'_>) -> Result<(), SemanticError> {
        match item.tag {
            GlobalTag::UsagePage => self.global.usage_page = Some(unsigned_value(item.data)),

            GlobalTag::LogicalMinimum => {
                self.global.logical_minimum = Some(signed_value(item.data))
            }
            GlobalTag::LogicalMaximum => {
                self.global.logical_maximum =
                    Some(maximum_value(item.data, self.global.logical_minimum));
            }

            GlobalTag::PhysicalMinimum => {
                self.global.physical_minimum = Some(signed_value(item.data))
            }
            GlobalTag::PhysicalMaximum => {
                self.global.physical_maximum =
                    Some(maximum_value(item.data, self.global.physical_minimum));
            }

            GlobalTag::UnitExponent => self.global.unit_exponent = Some(signed_value(item.data)),
            GlobalTag::Unit => self.global.unit = Some(unsigned_value(item.data)),

            GlobalTag::ReportSize => self.global.report_size = Some(unsigned_value(item.data)),
            GlobalTag::ReportId => {
                let id = unsigned_value(item.data);

                self.global.report_id = Some(
                    u8::try_from(id)
                        .ok()
                        .filter(|id| *id != 0)
                        .ok_or(SemanticError::InvalidReportId)?,
                );
            }
            GlobalTag::ReportCount => self.global.report_count = Some(unsigned_value(item.data)),

            GlobalTag::Push => self.global_stack.push(self.global.clone()),
            GlobalTag::Pop => {
                self.global = self
                    .global_stack
                    .pop()
                    .ok_or(SemanticError::GlobalStackUnderflow)?;
            }
            GlobalTag::Unknown(_) => {}
        }

        Ok(())
    }

    fn apply_local(&mut self, item: LocalItem<'_>) {
        let usage = || Usage {
            page: self.global.usage_page.unwrap_or(0),
            id: unsigned_value(item.data),
        };

        match item.tag {
            LocalTag::Usage => self.local.usages.push(usage()),
            LocalTag::UsageMinimum => self.local.usage_minimum = Some(usage()),
            LocalTag::UsageMaximum => self.local.usage_maximum = Some(usage()),
            _ => {}
        }
    }
}

// Callers can construct typed items without going through ItemIter.
fn validate_short_item_width(item: &Item<'_>) -> Result<(), SemanticError> {
    let width = match item {
        Item::Main(item) => item.data.len(),
        Item::Global(item) => item.data.len(),
        Item::Local(item) => item.data.len(),
        Item::Reserved(item) => item.data.len(),
        Item::Long(_) => return Ok(()),
    };

    if SHORT_ITEM_WIDTHS.contains(&width) {
        Ok(())
    } else {
        Err(SemanticError::InvalidShortItemWidth { width })
    }
}

fn maximum_value(data: &[u8], minimum: Option<i32>) -> i64 {
    if minimum.is_some_and(|min| min < 0) {
        i64::from(signed_value(data))
    } else {
        i64::from(unsigned_value(data))
    }
}

/// HID scalar payloads are little-endian and at most four bytes wide
fn unsigned_value(data: &[u8]) -> u32 {
    let mut bytes = [0; 4];

    bytes[..data.len()].copy_from_slice(data);
    u32::from_le_bytes(bytes)
}

/// Interpret the payload at its encoded width so the sign bit is extended
fn signed_value(data: &[u8]) -> i32 {
    match data {
        [] => 0,
        [value] => i32::from(i8::from_le_bytes([*value])),
        [low, high] => i32::from(i16::from_le_bytes([*low, *high])),
        [a, b, c, d] => i32::from_le_bytes([*a, *b, *c, *d]),
        _ => unreachable!("DescriptorBuilder::apply validates short-item widths"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{ItemIter, ItemType, MainItem, MainTag, RawItem, ShortItem};

    fn apply_descriptor(builder: &mut DescriptorBuilder, bytes: &[u8]) {
        for raw in ItemIter::new(bytes) {
            builder.apply(Item::from(raw.unwrap())).unwrap();
        }
    }

    #[test]
    fn invalid_short_items_preserve_global_local_and_stacked_state() {
        let mut builder = DescriptorBuilder::new();

        // Save page 1, then select page 9 and queue a local usage.
        apply_descriptor(&mut builder, &[0x05, 1, 0xA4, 0x05, 9, 0x09, 2]);

        let global = builder.global().clone();
        let local = builder.local().clone();
        let stack = builder.global_stack.clone();

        for data in [&[0; 3][..], &[0; 5]] {
            let global_item = |tag| Item::Global(GlobalItem { tag, data });

            for item in [
                global_item(GlobalTag::LogicalMinimum),
                global_item(GlobalTag::UsagePage),
                global_item(GlobalTag::Push),
                global_item(GlobalTag::Pop),
                Item::Local(LocalItem {
                    tag: LocalTag::Usage,
                    data,
                }),
                Item::Main(MainItem {
                    tag: MainTag::Input,
                    data,
                }),
                Item::Reserved(ShortItem {
                    prefix: 0x0F,
                    item_type: ItemType::Reserved,
                    tag: 0,
                    data,
                }),
            ] {
                assert_eq!(
                    builder.apply(item),
                    Err(SemanticError::InvalidShortItemWidth { width: data.len() }),
                    "{item:?}"
                );

                assert_eq!(builder.global(), &global);
                assert_eq!(builder.local(), &local);
                assert_eq!(builder.global_stack, stack);
            }
        }

        apply_descriptor(&mut builder, &[0xB4]);
        assert_eq!(builder.global().usage_page, Some(1));
    }

    #[test]
    fn builder_accepts_all_short_widths_and_ignores_reserved_and_long_items() {
        let mut builder = DescriptorBuilder::new();

        apply_descriptor(
            &mut builder,
            &[
                0x05, 9, // Usage Page (one byte)
                0x0A, 1, 2, // Usage (two bytes)
                0x0F, 1, 2, 3, 4, // Reserved (four bytes)
                0xFE, 3, 0x42, 1, 2, 3, // Long (three bytes)
                0xFE, 5, 0x43, 1, 2, 3, 4, 5, // Long (five bytes)
            ],
        );

        assert_eq!(builder.global().usage_page, Some(9));
        assert_eq!(
            builder.local().usages,
            [Usage {
                page: 9,
                id: 0x0201
            }]
        );

        apply_descriptor(&mut builder, &[0x80]); // Input (zero bytes)
        assert_eq!(builder.local(), &LocalState::default());
    }

    #[test]
    fn signed_values_use_little_endian_and_sign_extension() {
        let mut builder = DescriptorBuilder::new();

        // Logical Minimum (-256), encoded as a two-byte global item.
        apply_descriptor(&mut builder, &[0x16, 0x00, 0xFF]);

        assert_eq!(builder.global().logical_minimum, Some(-256));
    }

    fn apply_32_bit_maxima(builder: &mut DescriptorBuilder, value: u32) {
        let [a, b, c, d] = value.to_le_bytes();
        apply_descriptor(builder, &[0x27, a, b, c, d, 0x47, a, b, c, d]);
    }

    #[track_caller]
    fn assert_maxima(builder: &DescriptorBuilder, logical: i64, physical: i64) {
        let state = builder.global();

        assert_eq!(
            (state.logical_maximum, state.physical_maximum),
            (Some(logical), Some(physical))
        );
    }

    #[test]
    fn maxima_preserve_all_32_bits_with_absent_or_nonnegative_minima() {
        // Both minima are absent, zero or positive.
        for minima in [&[][..], &[0x15, 0, 0x35, 0], &[0x15, 1, 0x35, 1]] {
            let mut builder = DescriptorBuilder::new();
            apply_descriptor(&mut builder, minima);

            for value in [0x7fff_ffff, 0x8000_0000, u32::MAX] {
                apply_32_bit_maxima(&mut builder, value);
                let expected = i64::from(value);
                assert_maxima(&builder, expected, expected);
            }
        }
    }

    #[test]
    fn negative_minima_sign_extend_maxima_at_the_encoded_width() {
        let mut builder = DescriptorBuilder::new();

        // Both minima are i32::MIN.
        apply_descriptor(&mut builder, &[0x17, 0, 0, 0, 0x80, 0x37, 0, 0, 0, 0x80]);

        apply_descriptor(&mut builder, &[0x24, 0x44]);
        assert_maxima(&builder, 0, 0);

        apply_descriptor(&mut builder, &[0x25, 0x80, 0x45, 0x80]);
        assert_maxima(&builder, -128, -128);

        apply_descriptor(&mut builder, &[0x26, 0, 0x80, 0x46, 0, 0x80]);
        assert_maxima(&builder, -32_768, -32_768);

        apply_32_bit_maxima(&mut builder, 0x8000_0000);
        assert_maxima(&builder, i64::from(i32::MIN), i64::from(i32::MIN));

        apply_32_bit_maxima(&mut builder, 0x7fff_ffff);
        assert_maxima(&builder, i64::from(i32::MAX), i64::from(i32::MAX));
    }

    #[test]
    fn push_and_pop_preserve_independent_logical_and_physical_ranges() {
        let mut builder = DescriptorBuilder::new();
        apply_descriptor(&mut builder, &[0x15, 0, 0x35, 0xFF]);
        apply_32_bit_maxima(&mut builder, u32::MAX);
        assert_maxima(&builder, i64::from(u32::MAX), -1);
        let original = builder.global().clone();

        // Push, then reverse which minimum is negative.
        apply_descriptor(&mut builder, &[0xA4, 0x15, 0xFF, 0x35, 0]);
        apply_32_bit_maxima(&mut builder, u32::MAX);
        assert_maxima(&builder, -1, i64::from(u32::MAX));

        apply_descriptor(&mut builder, &[0xB4]);
        assert_eq!(builder.global(), &original);
    }

    #[test]
    fn local_usages_reset_after_main_item() {
        let mut builder = DescriptorBuilder::new();

        // Usage Page (Button), Usage (1), then Input.
        apply_descriptor(&mut builder, &[0x05, 0x09, 0x09, 0x01, 0x81, 0x02]);

        assert!(builder.local().usages.is_empty());
        assert_eq!(builder.global().usage_page, Some(0x09));
    }

    #[test]
    fn push_and_pop_restore_global_state() {
        let mut builder = DescriptorBuilder::new();

        // Page 1, Push, Page 9, Pop.
        apply_descriptor(&mut builder, &[0x05, 0x01, 0xA4, 0x05, 0x09, 0xB4]);

        assert_eq!(builder.global().usage_page, Some(0x01));
    }

    #[test]
    fn tag_number_is_decoded_in_its_type_context() {
        let tags: Vec<_> = ItemIter::new(&[0x81, 0, 0x85, 1, 0x89, 2])
            .map(|raw| Item::from(raw.unwrap()))
            .collect();

        assert!(matches!(tags[0], Item::Main(_)));
        assert!(matches!(tags[1], Item::Global(_)));
        assert!(matches!(tags[2], Item::Local(_)));
    }

    #[test]
    fn raw_items_retain_borrowed_payloads() {
        let bytes = [0x05, 0x01];
        let RawItem::Short(item) = ItemIter::new(&bytes).next().unwrap().unwrap() else {
            panic!("expected short item");
        };

        assert_eq!(item.data.as_ptr(), bytes[1..].as_ptr());
    }
}
