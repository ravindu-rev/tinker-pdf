# What the projections of the facade are, beside what its sources say
# (docs/design/bindings-write.md, *The projection is generated*). A line is a
# word and what it says; xtask/src/projection/spec.rs reads them.

# The live objects some surface has by hand, by what it calls each there: their
# own names, or the ones after `=`.
carried Document all
carried DocumentEditor all=Editor
carried DocumentBuilder all=Builder dotnet=DocumentBuilder python=DocumentBuilder
carried PageBuilder all
carried EditCheckpoint all=Checkpoint

# Those a name (7.3.5) is a number of, and the calls that take what another
# document names beside what their answer does.
interns Document DocumentEditor DocumentBuilder Page CosDocument
table CosDocument::difference theirs=other
table DocumentEditor::difference theirs=other
table DocumentEditor::graft value=map

# What another part of the facade holds as well.
shared CosDocument CountingSource ShreddedSource

# The traits an object of any type of crosses.
trait ByteSource SliceSource CountingSource ShreddedSource
trait FontProvider SimpleFontProvider
generic CountingSource S=ByteSource
generic ShreddedSource S=ByteSource

# Names every language has a type of its own for.
name Object PdfObject
name Path PdfPath

area basics
step SU-12.77
cross Rect::* Quad::* BuildInfo build_info
# They take the object model's `Object` and `Dict`.
leave Rect::from_array SU-12.29
leave Rect::of SU-12.29
leave Rect::read SU-12.29
script first-values

area warnings
step SU-12.28
cross WarningKind::* MultipleMasterInstance::* CalculatorToken::*
cross HandlerNote::* CMapSection::* CMapWarning::* ProgramKey::* RichTextFault::* cbz::InflateWarning::*
cross Sanitise::* SanitiseReport::* Removal::* RemovedEntry::* PathStep::* EntryHolder::* DeletedObject::*
cross ObjRef
script warning-kinds

area documents
step SU-12.27
cross Page Document::page Document::pages Document::readable Document::permissions Document::auth_level
cross Page::index Page::rotation Page::user_unit
cross Page::media_box Page::crop_box Page::bleed_box Page::trim_box Page::art_box
cross Permissions::* PageBoundary::* Metadata::* Date::* Trapped::* MetadataSync::*
cross OutlineItem::* Destination Target DestKind AttachError AuthError AuthLevel DocumentError PageLabelError
cross Defect::* DefectKind::* Tier::* kind_counts tier_counts
cross DocumentEditor::page_box DocumentEditor::page_rotation DocumentEditor::set_info DocumentEditor::validate
# What those say with.
cross TreeWriteError::* LadderLevel::* OutlineStyle::*
cross EventVerdict::* CalcError::* FillRejection::* FillError::* ScriptError::* Trigger::*
number Permissions raw from_raw
number ScriptPolicy bits from_bits
script documents

area model
step SU-12.29
cross Document::shared_cos CosDocument CosDocument::auth_level CosDocument::authenticate CosDocument::bytes
cross CosDocument::catalog CosDocument::difference CosDocument::encrypt_params CosDocument::get
cross CosDocument::header_version CosDocument::is_encrypted CosDocument::last_startxref
cross CosDocument::max_object_number CosDocument::object_stream_decodes CosDocument::open
cross CosDocument::open_appended CosDocument::permissions CosDocument::reopen CosDocument::resolve
cross CosDocument::resolve_key CosDocument::revision_count CosDocument::revision_range
cross CosDocument::revision_bytes CosDocument::revision_changes CosDocument::at_revision
cross CosDocument::roll_back CosDocument::revisions CosDocument::stream_decoded
cross CosDocument::stream_image_input CosDocument::stream_raw CosDocument::stream_raw_encrypted
cross CosDocument::trailer CosDocument::warnings CosDocument::xref
cross Object::* Dict::* PdfString::* StreamObj::* ObjRef::new XrefEntry::* XrefTable::* Revision::*
cross CosError::*
cross Rect::from_array Rect::of Rect::read
wraps Dict entries from_entries
generic Rect::of R=CosDocument
generic Rect::read R=CosDocument
# A place to change a value in, and a size asked for in advance.
leave Dict::values_mut refused
leave Dict::with_capacity refused
# What those say with.
cross CosOpenError Reopened FullOpen EncryptParams CryptFilterParams FilterError Capability Warning
cross RevisionError::* RevisionChanges::* ObjectChange::* ObjectChangeKind::* Difference::* DifferenceKind::*
script object-model

area object_edits
step SU-12.30
cross DocumentEditor::new DocumentEditor::shared_document DocumentEditor::view DocumentEditor::allocate
cross DocumentEditor::get DocumentEditor::put DocumentEditor::put_stream StreamData DocumentEditor::delete
cross DocumentEditor::object_at DocumentEditor::entry_at DocumentEditor::set_entry DocumentEditor::remove_entry
cross ObjectPath::* ObjectPathError::* Document::graft_map GraftMap::* DocumentEditor::graft
cross DocumentEditor::graft_page DocumentEditor::copy_object DocumentEditor::difference
cross DocumentEditor::catalog DocumentEditor::set_catalog DocumentEditor::set_trailer_entry
cross DocumentEditor::add_name_tree DocumentEditor::add_number_tree DocumentEditor::page_ref
cross DocumentEditor::page_refs DocumentEditor::stream_bytes DocumentEditor::changed_numbers
cross DocumentEditor::has_changed
leave GraftMap::source refused
script object-edits

area sources
step SU-12.31
cross ByteSource SliceSource::* CountingSource::* ShreddedSource::* SourceMiss::* CHUNK_SIZE
cross Document::open_streaming OpenError::* ArchiveRefusal::*
cross Document::is_streamed Document::whole_file_fetched Document::main_table_fetched
cross Document::first_page_end Document::ladder_level
cross CosDocument::open_source CosDocument::is_streamed CosDocument::first_page_end
cross CosDocument::first_page_object CosDocument::main_table_fetched CosDocument::hint_tables_read
cross CosDocument::whole_file_fetched CosDocument::ladder_level CosDocument::complete_validation
cross CosDocument::answers_as_buffered
script sources

area font_seam
step SU-12.32
cross FontProvider SimpleFontProvider::* fonts::bundled FontRequest::* CharacterCollection::*
cross FaceDescription::* describe_faces face_of_member MAX_DESCRIBED_FACES
cross Document::with_fonts Document::with_metric_matching Document::metric_matching
script font-seam

area scripts
step SU-12.33
cross Script::* ScriptBudget::* ScriptScope::* ScriptSummary::* DocumentScript::* ScriptPolicy::*
cross Document::catalog_scripts Document::document_scripts Document::script_summary
script document-scripts

area graphics_state
step SU-12.34
cross StateMask::* MaskKind::* TransparencyGroup::* TilingPattern::* DeviceSpace::* PageBuilder::draw Path::*
cross PathStyle::* Stroke::* Fill::* QUARTER_ARC PageBuilder::set_media_box PageBuilder::set_trim_box
cross PageBuilder::set_rotation DocumentBuilder::add_content_text_with ContentTextError ContentTextProblem::*
# What those say with.
cross TilingType LineCap LineJoin ArchivalRefusal
script graphics-state

area colour_spaces
step SU-12.4
cross PageBuilder::shading DocumentBuilder::add_shading DocumentBuilder::add_shading_pattern
cross DocumentBuilder::add_icc_color_space PageBuilder::set_fill_icc PageBuilder::set_stroke_icc CieSpace::*
cross DocumentBuilder::add_cie_color_space PageBuilder::set_fill_cie PageBuilder::set_stroke_cie Function Shading
cross ShadingPattern
script colour-spaces

area tints
step SU-12.11
cross DocumentBuilder::add_separation_color_space DocumentBuilder::add_device_n_color_space_with
cross PageBuilder::set_fill_tint PageBuilder::set_stroke_tint CalculatorOp
script tints

area images
step SU-12.35
cross ImageData::* CompressedImage::* ImageFilter::* CcittParams::* SoftMask::* ImageColorSpace::*
cross ImageOrientation::* picture_shown PictureShown::* ImageResolution::* LengthUnit DocumentBuilder::orient_image
cross DocumentBuilder::image_matrix Jbig2Image::* PictureFile::* Picture::* PictureFormat::* PictureError
cross ImagePages::* ImagePagesError::* ImagePagesProblem::* DocumentBuilder::add_image_pages
# It holds what `read_owned` hands it, and what `read` does is another's.
leave PictureFile::read refused
script compressed-images

# What a render is drawn by crosses as itself: a copy costs what its pixels do.
object Bitmap
carried Bitmap all
generic Document::walk_pages T=u64
generic ImageOrientation::shown T=u32
generic ImageOrientation::shown T=f64 shown_size

area rendering
step SU-12.36
cross RenderOptions::* Page::render Usage::* LayerOptions::* LayerUser::* PixelFormat::* Spots::* TooManySpots::*
cross MAX_SPOT_PLATES PixelRegion::* RenderWarning::* Color::* HardEdge::* SubpixelOrder::* Cull::* Black::*
cross ContentClass ForcedColours::* Parallelism::* CancelToken::* SoftProof::* IntentProof::* ProofDisplay::*
cross ProofError::* IccError::* CalculatorLimit SpectralRefusal ProofUnavailable::* Page::render_bilevel Bilevel::*
cross Screening::* IccDestination::* DestinationError::* BitmapSpace::* CacheLimits::* Document::cache_limits
cross Document::with_cache_limits Page::pixel_size SRGB_PROFILE Hinting::* three_d::ArtworkRendering
script render-options

area bitmaps
step SU-12.37
cross Bitmap Bitmap::colour_count Bitmap::components Bitmap::converted Bitmap::from_png Bitmap::gamma
cross Bitmap::grayscale Bitmap::greyness Bitmap::invert Bitmap::invert_luminance Bitmap::is_monochrome
cross Bitmap::is_unicolour Bitmap::scaled Bitmap::subsampled Bitmap::tint Bitmap::to_png Bitmap::to_netpbm
cross PngError::* ChunkType::* PngReadError::* PageAnalysis::* Page::analysis Page::greyness Greyness::*
cross GreyThresholds::* Marks::* Overprint::* NetpbmKind::*
script bitmaps

area separations
step SU-12.38
cross Plate::* PlateKind::* PlateUse::* SeparationOptions::* Separations::* SpotColorant::* Page::separations
cross Page::spot_colorants MAX_PLATE_BYTES
script separations

area page_walks
step SU-12.39
cross Document::walk_pages Document::render_pages
script page-walks

shared Work

area counted
step SU-12.40
cross Stats::* Work::* Bitmap::to_png_counted Document::page_counted Document::page_count_counted
cross DocumentEditor::count_work DocumentEditor::work DocumentEditor::save_counted
cross DocumentEditor::stream_bytes_counted DocumentEditor::view_counted CosDocument::open_counted
cross CosDocument::reopen_counted CosDocument::get_counted CosDocument::stream_decoded_counted
cross CosDocument::stream_image_input_counted
cross WriteOptions WriteMode Encryption BrotliLevel::* DeflateLevel::* FileIdentifier ObjectSyntax StreamCoding StreamRoles::*
script counted

number CharFlags bits from_bits
number VectorFlags bits from_bits
number FontFlags bits from_bits
name TextWriter PdfTextWriter

area text
step SU-12.22
cross StructureTree::* StructElement::* StructuredText::* StructuredNode::* ReadingOrder::* InferredOrder::*
cross InferredPages::* PageTables::* InferredTables::* TextFormat::* TextWriter::* Document::fonts
cross DocumentFont::* Unmapped CharBoxes FontMetrics::* FontFormat::* FontFlags::* FontMetricsError::*
cross DeclineReason Document::inferred_order Document::inferred_orders Document::inferred_pages
cross Document::structure Document::text_pages Document::word_boxes FontKind FontProgram HeaderEvidence
cross HyphenCounts::* InferenceOptions InferenceWarning InferredBlock InferredCell InferredTable LineDirection
cross MarkedProps::* OrderedText::* Page::inferred_order Page::inferred_tables Page::stated_tables
cross Page::structured_text Page::table_rules Page::tables Page::text_frame Page::text_in Page::text_with
cross Page::word_boxes PageFrame PlainText PlainTextOptions Role StatedCell StatedTable StructKid
cross StructureWarning TEXT_FORMAT_VERSION TSV_HEADER TableEvidence TableOptions TableRule TableRules
cross TableSource TableWarning TextBlock Alignment::* TextChar TextLine TextLine::words TextOptions TextClip
cross TextRect::* TextPage TextPage::blocks TextPage::into_blocks TextPage::lines TextPage::new
cross TextPage::plain_text TextPage::plain_text_with TextPage::serialize TextSource TextWarning TextWord
cross Unmapped::text WordBlock WordBox WordBoxOptions::* WordBoxes::* WordLine WordPage WordParagraph
cross WritingMode reading_order::* structure::* tables::* Page::text_counted Document::inferred_orders_counted
cross Page::layout_text LayoutOptions LayoutMode LayoutText LayoutWarning MAX_LAYOUT_COLUMNS MAX_LAYOUT_ROWS
cross TextPage::hit TextPage::select TextPage::select_between Selection::* SelectionQuad::* Snap
cross TextPosition::* Page::regions PageRegions::* Region::* RegionItem::* RegionRole::* Document::layout_text
cross LineEnding::* PageBreak::* Document::layout_text_ranges TextEncoding::* SingleByte::* MultiByte::*
cross TextPage::selection_text TextPage::rectangle_text Page::view_to_user Page::user_to_view CharFlags::*
cross TableFormat InferredTable::serialize StatedTable::serialize InferredCell::plain_text
cross StatedCell::plain_text TableWriter::* TABLE_FORMAT_VERSION NestedTable Document::with_known_faces
cross Document::outline_matches OutlineMatches::* MatchedFont::* write_matched_to_unicode CorrectionOutcome::*
cross DocumentEditor::add_to_unicode ToUnicodeAdded::* ToUnicodeError::* Document::tables DocumentTables::*
cross TablePage::* DocumentTable::* TablePart::* TableGrid WriterOptions::* ImageBlock::* Page::image_blocks
cross Template::* TemplateValues::* TemplateValue::* TemplateWarning::* Page::text_model ModelOptions
cross ModelPage ModelWarning VectorBlock VectorFlags::* MAX_VECTOR_BLOCKS Document::text_model TextModel::*
cross TextSpan::* Page::math MathOptions MathZone::* MathElement MathSource MathWarning MAX_MATH_GLYPHS
cross MAX_MATH_DEPTH math::canonical
leave TextModel::walk refused
# What those say with.
cross AssociatedFile FileRelationship ListAttributes ListNumbering NamespaceAttributes TableAttributes
cross TableScope
script text-structure

area ocr
step SU-12.41
cross ocr::* XmlConstruct XmlError
script ocr-layer

area reports
step SU-12.42
cross Document::archive ArchiveReport::* ArchiveWarning::* ComicInfo::* ComicInfoDefect::* Container::*
cross PageDefect::* PageOrigin::* Dialect::* XpsElementDefect::* XpsPageDefect::* epub::BookCost
cross epub::BookLayout::* epub::BookOptionDefect epub::SpineDefect cbz::ZipWarning cbz::RarWarning
cross cbz::SevenZipWarning cbz::TarWarning
# What those say with.
cross BoxLayoutWarning Cff2Error Cff2Index HostRefusal HostTally ResourceName SvgReadRefusal SvgReadWarning
cross VariationError XmlWarning standalone::TranslationDefect
script archive-report

area epub_package
step SU-12.43
cross epub::ocf::* epub::package::* epub::nav::* epub::obfuscation::* epub::Limits::* epub::Routing
cross epub::route epub::synthesise epub::DEFAULT_FONT_SIZE epub::DEFAULT_PAGE epub::MAX_EPUB_FALLBACK_DEPTH
cross epub::MAX_EPUB_MANIFEST_ITEMS epub::MAX_EPUB_SPINE_ITEMS epub::MAX_OCF_PATH_LEN epub::MAX_PAGE_SIDE
cross epub::PAGE_MARGIN
# They hand over what answers for a book's remote resources.
leave epub::ocf::Ocf::host SU-12.65
leave epub::ocf::Ocf::with_host SU-12.65
# What its limits are of.
cross BoxLayoutLimits::* CssLimits::* SvgLimits::* XmlLimits::*
script epub-package

area epub_markup
step SU-12.44
cross epub::xhtml::*
script epub-markup

area epub_faces
step SU-12.45
cross epub::typeface::*
script epub-faces

area xps_package
step SU-12.46
cross xps::opc::* xps::Limits::* xps::Routing xps::route xps::dialect_of xps::fixed_representation_dialect
cross xps::FIXED_DOCUMENT_MEDIA_TYPE xps::FIXED_DOCUMENT_SEQUENCE_MEDIA_TYPE xps::FIXED_PAGE_MEDIA_TYPE
cross xps::MAX_XPS_COLOUR_CHANNELS xps::MAX_XPS_ELEMENTS xps::MAX_XPS_GLYPHS xps::MAX_XPS_PAGES
cross xps::MAX_XPS_PARTS xps::MAX_XPS_RESOURCE_DEPTH xps::MAX_XPS_SEGMENTS xps::MAX_XPS_VISUAL_DEPTH
cross xps::OPENXPS_FIXED_REPRESENTATION xps::OPENXPS_NAMESPACE xps::OPENXPS_REQUIRED_RESOURCE
cross xps::UNITS_TO_POINTS xps::XPS_1_0_FIXED_REPRESENTATION xps::XPS_1_0_NAMESPACE
cross xps::XPS_1_0_REQUIRED_RESOURCE
script xps-package

area xps_fonts
step SU-12.47
cross xps::font::*
script xps-fonts

area comics
step SU-12.48
cross cbz::*
leave cbz::InflateWarning SU-12.28
leave cbz::InflateWarning::as_str SU-12.28
leave cbz::ZipWarning SU-12.42
leave cbz::RarWarning SU-12.42
leave cbz::SevenZipWarning SU-12.42
leave cbz::TarWarning SU-12.42
script comic-archives
