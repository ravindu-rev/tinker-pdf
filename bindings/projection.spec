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
cross Document::prefetch_ranges
cross Page::index Page::rotation Page::user_unit
cross Page::media_box Page::crop_box Page::bleed_box Page::trim_box Page::art_box
cross Permissions::* PageBoundary::* Metadata::* Date::* Trapped::* MetadataSync::*
cross OutlineItem::* Destination Target DestKind AttachError AuthError AuthLevel DocumentError PageLabelError
cross Document::authenticate_with_file_key Document::file_key Document::encryption EncryptionReport
cross EncryptionCipher OpenedBy PasswordEncoding FileKeyError
cross Defect::* DefectCategory::* DefectKind::* Tier::* category_counts kind_counts tier_counts
cross DocumentEditor::page_box DocumentEditor::page_rotation DocumentEditor::set_info DocumentEditor::validate
# What those say with.
cross TreeWriteError::* LadderLevel::* OutlineStyle::*
cross EventVerdict::* CalcError::* FillRejection::* FillError::* ScriptError::* Trigger::*
number Permissions raw from_raw
number ScriptPolicy bits from_bits
script documents

area feature_report
step SU-12.27
cross Document::feature_report feature_report::*
script feature-report

area xmp
step SU-12.27
cross Document::xmp xmp::*
script xmp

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
cross CosDocument::trailer CosDocument::warnings CosDocument::xref CosDocument::authenticate_with_file_key
cross CosDocument::encryption CosDocument::prefetch_ranges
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
cross inspect::* space_audit::* json_form::*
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
cross PageBuilder::set_rotation PageBuilder::set_user_unit DocumentBuilder::add_content_text_with ContentTextError ContentTextProblem::*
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
cross Hairlines::*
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
cross Document::archive ArchiveReport::* ArchiveWarning::* ArchiveTotal::* ComicInfo::* ComicInfoDefect::* Container::*
cross PageDefect::* PageOrigin::* Dialect::* XpsElementDefect::* XpsPageDefect::* epub::BookCost
cross epub::BookLayout::* epub::BookOptionDefect epub::SpineDefect cbz::ZipWarning cbz::RarWarning
cross cbz::SevenZipWarning cbz::TarWarning
# What those say with.
cross BoxLayoutWarning Cff2Error Cff2Index HostRefusal HostTally ResourceName SvgReadRefusal SvgReadWarning
cross VariationError XmlWarning standalone::TranslationDefect
script archive-report

area epub_package
step SU-12.43
cross epub::ocf::* epub::package::* epub::nav::* epub::overlays::* epub::obfuscation::* epub::Limits::*
cross epub::Routing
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

generic LayerMembership L=LayerId
generic LayerMembership L=ObjRef EditorLayerMembership
generic LayerExpression L=LayerId
generic LayerExpression L=ObjRef EditorLayerExpression
generic NewLayerConfiguration L=LayerId
generic NewLayerConfiguration L=ObjRef EditorLayerConfiguration
generic LayerEntry L=LayerId
generic LayerEntry L=ObjRef EditorLayerEntry
made page_objects::ParagraphEdit of paragraph text
made Border styled
# What a surface has by hand, and its comparison program, is called that.
name three_d::scene::Blend ThreeDSceneBlend
name three_d::scene::Shown ThreeDSceneShown
made three_d::scene::Section of
made geo::GeoMeasure of
generic three_d::scene::Palette T=three_d::scene::Light three_d::scene::Lights
generic three_d::scene::Palette T=three_d::scene::Material three_d::scene::Materials
generic three_d::scene::Palette T=three_d::scene::Model three_d::scene::Models
generic three_d::scene::Palette T=three_d::scene::Motion three_d::scene::Motions
generic three_d::scene::Palette T=three_d::scene::Node three_d::scene::Nodes
generic three_d::scene::Palette T=three_d::scene::Shader three_d::scene::Shaders
generic three_d::scene::Palette T=three_d::scene::Texture three_d::scene::Textures
generic three_d::scene::Palette T=three_d::scene::View three_d::scene::Views
number AnnotationFlags raw from_raw
arms AnnotationPayload of AnnotationKind Shape=Square TextMarkup=Highlight
wraps three_d::scene::Name as_bytes from_bytes
wraps page_objects::ObjectId path from_path
object three_d::scene::Picture
object three_d::Artwork
object VisualComparison
object VisualPage
object page_objects::Replaced

area layers
step SU-12.10
cross PageBuilder::begin_optional PageBuilder::end_optional DocumentBuilder::add_named_destination
cross DocumentEditor::add_named_destination DocumentBuilder::add_layer DocumentBuilder::add_layer_membership
cross DocumentBuilder::add_layer_configuration DocumentBuilder::set_layer_order
cross DocumentBuilder::set_radio_layers DocumentBuilder::lock_layer DocumentEditor::set_layer_visible
cross DocumentEditor::set_layer_visible_in DocumentEditor::set_layer_locked DocumentEditor::set_layer_order
cross DocumentEditor::set_radio_layers DocumentEditor::add_layer DocumentEditor::remove_layer
cross DocumentEditor::add_layer_membership DocumentEditor::add_layer_configuration
cross DocumentEditor::remove_layer_configuration DocumentEditor::choose_layer_configuration
cross DocumentEditor::set_layer_of DocumentEditor::is_layer LayerUsage PageElement PrintElement
cross LayerMembership::* LayerPolicy LayerExpression NewLayerConfiguration::* LayerBase LayerEntry LayerId::*
cross DestKind::is_writable
script layers

area page_objects
step SU-12.54
cross page_objects::* DocumentEditor::page_contents DocumentEditor::page_resources
cross DocumentEditor::name_resource DocumentEditor::revision DocumentEditor::upcoming BlendMode::pdf_name
# What those say with.
cross BlendMode ColorFamily
script page-objects

area revisions
step SU-12.57
cross merge_documents MergeSource MergedDocuments MergeRefusal Document::revision_count
cross Document::revision_range Document::revision_bytes Document::at_revision Document::roll_back
cross Document::revision_changes MergeError::* MergeOptions::* Renaming::* OutlineMode::* Merged::*
cross Renamed::* NameKind::* MergeWarning::* MergeWarningKind::* Document::compare_text Comparison
cross Comparison::serialize Comparison::annotate ComparisonChange ComparisonFormat::* ChangeClass::*
cross ChangeSide ChangeFormat ChangeRegion ChangeMark CompareWarning::* CompareError::* ComparedDocument::*
cross COMPARISON_FORMAT_VERSION MAX_EDITS_SEARCHED MAX_COMPARED_WORDS Page::compare_visually
cross Page::compare_overlaid VisualOptions IgnoredRegion OverlayColours VisualObjects VisualObject
cross VisualObjectKind VisualObjectChange VisualObjectPlace Document::compare_visually VisualComparison
cross VisualComparison::is_same VisualComparison::serialize VisualPair VISUAL_COMPARISON_FORMAT_VERSION
cross VisualPage VisualPage::is_same VisualSide VisualRegion
script revisions

area attachments
step SU-12.58
cross DocumentEditor::attached_file DocumentEditor::replace_attached_file DocumentEditor::detach_file
cross DocumentEditor::detach_files DocumentEditor::embed_file Detached Document::embedded_file_info
cross Document::embedded_file_data EmbeddedFileInfo::* EmbeddedFileData FileChecksum
# What those say with.
cross Attachment EmbeddedFile
script attachments

area page_assembly
step SU-12.60
cross page_ranges::* geometry::* overlay::* impose::* split::*
# What those say with.
cross BilevelCodec ContinuousCodec EmbedReport EmbedWarning EmbeddedFont EmbeddedFormat FontEmbedding
cross FontPolicy ImageCoding ImageOutcome ImagePolicy ImageRecoding ImageReport JpegHuffman JpegProcess
cross JpegTables LeftFont LeftReason MeasuredAt Recoded Resampling SampleCodec SaveOptions Saved
cross StampPlacement SubsetOutcome SubsetReport Subsetted Type3Subsetted Untouched UntouchedImage
cross UntouchedImageReason UntouchedReason pagination::PageSet pagination::Parity subset::Apart
cross subset::ApartReason subset::DroppedProgram subset::Joined subset::KeptProgram subset::KeptReason
cross subset::Standard14Report subset::Type1CffRefusal subset::Unconverted subset::UnconvertedReason
cross subset::UnionRefusal write::ContentOutcome write::ContentPolicy write::ContentReport write::ExternalFile
cross write::ExternalFiles write::ExternalRefusal write::ExternalReport write::ExternalStreams
cross write::FilterReport write::InternalisedStream write::KeptStream write::KeptStreamReason
cross write::LeftExternal write::MinifiedStream write::Standard14Outcome write::Standard14Programs
cross write::Type1Programs
script page-assembly

area settings
step SU-12.63
cross bookmarks::* Document::language Document::page_mode Document::page_layout Document::mark_info
cross DocumentEditor::set_language DocumentEditor::set_page_mode DocumentEditor::set_page_layout
cross DocumentEditor::set_mark_info PageMode::* PageArrangement::* MarkInfo::* Document::page_label_ranges
cross thumbnails::* Page::thumbnail DocumentEditor::set_page_thumbnail DocumentEditor::remove_page_thumbnails
cross Document::article_threads DocumentEditor::set_article_threads ArticleThread::* Bead::* ArticleError::*
cross Page::transition Page::display_duration DocumentEditor::set_page_transition
cross DocumentEditor::set_page_duration PageTransition::* TransitionStyle::* TransitionLines::*
cross TransitionMotion::* TransitionDirection::* transitions::* Document::repaired Document::first_repair
cross CosDocument::repaired CosDocument::first_repair RepairError::* Document::portfolio
cross Document::portfolio_files portfolio::* DocumentEditor::set_portfolio
cross DocumentEditor::set_portfolio_details DocumentEditor::move_portfolio_file PageTemplate::*
cross Document::page_templates DocumentEditor::page_templates DocumentEditor::spawn_page SpawnedPage::*
cross SpawnError::*
# What those say with.
cross LabelStyle OutlineEntry PageLabelRange SampleRefusal
script settings

area journal
step SU-12.67
cross DocumentEditor::begin_operation OpenOperation::* DocumentEditor::begin_attempt
cross DocumentEditor::end_attempt OpenAttempt DocumentEditor::keep_journal DocumentEditor::end_journal
cross DocumentEditor::limit_journal DocumentEditor::undo DocumentEditor::redo DocumentEditor::journal Journal
cross JournalEntry DocumentEditor::save_journal DocumentEditor::resume Document::resume JournalError::*
script journal

area export
step SU-12.68
cross Document::export export::* Export::* ExportBlock::* ExportOptions ExportWarning::*
script export

area measurement
step SU-12.70
cross measure::* geo::* Page::viewports Page::viewport_at Page::scale_at Page::scale_of Document::measured
# What those say with.
cross Annotation AnnotationAppearance::* AnnotationFlags::* AnnotationKind AnnotationPayload AnnotationPayload::of AppearanceKind Border
cross BorderEffect FileSpec LineState Linked PathSegment RichText Turned annotate::AnnotateError
cross annotate::Fault
script measurement

area artwork
step SU-12.74
cross three_d::* Page::artworks Document::artwork
leave three_d::ArtworkRendering SU-12.36
leave three_d::scene::Palette::find_mut refused
leave three_d::scene::Staged::draw refused
script artwork

trait ResourceProvider fn
trait DocumentHandler fn
trait SecurityHandler fn
asks SecurityHandler::decrypt
made HostKey new key streams
trait StandIns fn
methods FromHtml DocumentBuilder
methods typeset::SetText DocumentBuilder
made typeset::TextStyle of fonts size
made pagination::RecordedStyle new fonts size
generic form_data::ButtonLooks T=form_data::FdfObject
generic form_data::ButtonLooks T=form_data::FdfNamedPage form_data::ButtonPageLooks
generic HtmlBox::lay_out_with R=HostResources
generic HtmlBox::lay_out_tree_with R=HostResources
generic DocumentBuilder::from_html_with R=HostResources
generic DocumentBuilder::from_html_tree_with R=HostResources
generic DocumentBuilder::from_markdown_with R=HostResources
generic layout_api::Layout::pages_with R=HostResources
generic layout_api::Layout::in_box_with R=HostResources
generic layout_api::Layout::add_all T=layout_api::Block
generic layout_api::Division::add_all T=layout_api::Block
generic layout_api::Item::add_all T=layout_api::Block
generic layout_api::Cell::add_all T=layout_api::Block
generic layout_api::Paragraph::add_all T=layout_api::Inline
generic layout_api::Span::add_all T=layout_api::Inline
generic layout_api::Row::new T=layout_api::Cell
generic layout_api::Table::columns T=layout_api::Column
generic layout_api::List::items T=layout_api::Item
generic standalone::DataUrls R=HostResources
name layout_api::Image LayoutImage
name layout_api::Inline LayoutInline
name layout_api::Item LayoutItem
name layout_api::Line LayoutLine
name layout_api::Paragraph LayoutParagraph
from layout_api::Inline text layout_api::Span layout_api::Image
from layout_api::Block text layout_api::Inline layout_api::Span layout_api::Paragraph layout_api::Division layout_api::Image layout_api::Break layout_api::List layout_api::Table
from layout_api::Item layout_api::Block
from layout_api::Cell layout_api::Block
name Action PdfAction
function spelling::Dictionary
name media::Monitor MediaMonitor
name media::Fit MediaFit
generic media::Asked T=media::WindowAnchor media::AskedAnchor
object media::RichMedia
generic form_actions::FieldSelection::among R=CosDocument
generic media::Asked T=String media::AskedText
generic media::Asked T=media::MediaOffset media::AskedOffset
generic media::Asked T=[i64;2] media::AskedSize
generic media::Asked T=i64 media::AskedNumber
generic media::Asked T=f64 media::AskedPart
generic media::Asked T=bool media::AskedFlag
generic media::Asked T=Option<f64> media::AskedTimes
generic media::Asked T=[f64;3] media::AskedColour
generic media::Asked T=media::Fit media::AskedFit
generic media::Asked T=media::PlayDuration media::AskedDuration
generic media::Asked T=media::PlayWindow media::AskedWindow
generic media::Asked T=media::Monitor media::AskedMonitor
generic media::Chosen T=media::RichMediaConfiguration media::ChosenConfiguration
generic media::Chosen T=media::RichMediaView media::ChosenView
generic media::Asked T=media::WindowPosition media::AskedPosition
generic media::Asked T=media::Offscreen media::AskedOffscreen
generic media::Asked T=media::Resizing media::AskedResizing
generic media::Asked T=media::LanguageTexts media::AskedTexts

area builder_text
step SU-12.3
cross PageBuilder::glyphs PageBuilder::text_pieces PageBuilder::text_pieces_stated
cross DocumentBuilder::add_cid_font DocumentBuilder::glyph_run DocumentBuilder::add_embedded_font_at
cross DocumentBuilder::add_cid_font_at FontInstance::* FontCoordinate::* ColourGlyph
cross DocumentBuilder::add_colour_font DocumentBuilder::add_colour_glyph DocumentBuilder::colour_glyph_run
cross DocumentBuilder::has_colour_glyph DocumentBuilder::decide_glyph_text DocumentBuilder::glyph_run_stated
cross DocumentBuilder::colour_glyph_run_stated Glyph PieceText PlacedGlyph StatedGlyphs TextPiece
cross colour_glyphs::* shaping::* DocumentBuilder::text_font DocumentBuilder::simple_text_font
cross DocumentBuilder::cjk_font CjkFont::* CjkFontError::* DocumentBuilder::draw_on
cross DocumentBuilder::glyph_readings DocumentBuilder::write_stated GlyphReading typeset::*
script builder-text

area annotations
step SU-12.7
cross DocumentEditor::import_page DocumentEditor::keep_pages DocumentEditor::part_page
cross DocumentEditor::flatten_annotations DocumentEditor::add_annotation DocumentEditor::add_uri_link
cross DocumentEditor::link_regions Page::annotation_list AnnotationList::* MAX_ANNOTATION_BYTES
cross Page::annotations DocumentEditor::add_image_stamp DocumentEditor::add_popup_window
cross DocumentEditor::set_stand_ins StandIn StandInAsked StandIns BlendMode::from_name
cross DocumentEditor::add_annotation_stated DocumentEditor::text_version annotate::*
cross DocumentEditor::update_annotation DocumentEditor::annotation_object DocumentEditor::remove_annotation
cross DocumentEditor::unfit_tie DocumentEditor::unfit_change DocumentEditor::tie
cross DocumentEditor::set_link_target DocumentEditor::has_named_destination
cross DocumentEditor::refresh_annotations DocumentEditor::redraw_annotation
cross DocumentEditor::set_annotation_appearance DocumentEditor::remove_annotation_appearance
cross DocumentEditor::remove_annotations Page::annotations_from DocumentEditor::leave_files
cross DocumentEditor::flatten FlattenPolicy::* FlattenUsage Flattened KeptAnnotation WhyKept
cross DocumentEditor::page_of_annotation
leave annotate::AnnotateError SU-12.70
leave annotate::Fault SU-12.70
# What those say with.
cross DisplayList Page::display_list TurnedBox::*
cross Annotation::* AnnotationKind::* AnnotationPayload::* AppearanceKind::* Border::*
leave Annotation SU-12.70
leave AnnotationKind SU-12.70
leave AnnotationPayload SU-12.70
leave AnnotationPayload::of SU-12.70
leave AppearanceKind SU-12.70
leave Border SU-12.70
leave Annotation::callout_mut refused
leave Annotation::endings_mut refused
leave Annotation::open_mut refused
leave Annotation::path_mut refused
leave Annotation::quads_mut refused
leave Annotation::strokes_mut refused
leave Annotation::vertices_mut refused
script annotations

area forms
step SU-12.8
cross DocumentEditor::reset_form DocumentEditor::set_field_values DocumentEditor::set_calculated_values
cross AddFieldError Document::calculation_order Document::form_fields DocumentEditor::add_field
cross DocumentEditor::add_fields AddFieldRejection DocumentEditor::unique_field_name
cross DocumentEditor::fields_within DocumentEditor::recalculate_under DocumentEditor::set_field_value Field::*
cross FieldKind FieldValue::* NewField::* NewFieldKind FieldLook::* FieldBorder::* FieldBorderStyle
cross ButtonFace::* CaptionPlace::* ChoiceOption::* field_flags::* DocumentEditor::select_options
cross DocumentEditor::fill_rich_text Document::field_look Document::button_face DocumentEditor::field_look
cross DocumentEditor::button_face form_data::FieldData form_data::FormData::from_fields
cross form_data::FormDataError form_data::FormDataWarning form_data::MAX_FORM_DATA_BYTES
cross form_data::XFDF_NAMESPACE form_data::apply form_data::read_fdf form_data::read_xfdf Keystroke::*
cross DisplayString::* FieldScripts::* form_data::FdfFile::* form_data::FdfMatch form_data::FdfField::*
cross form_data::FdfOption::* form_data::ButtonLooks::* form_data::FdfScripts::* form_data::FdfNamedFile::*
cross form_data::FdfData::* form_data::FdfObject::* form_data::AppliedFdf::* form_data::FdfRejection
cross form_data::UnfitEntry::* form_data::FdfEntry form_data::FdfPage::* form_data::FdfTemplate::*
cross form_data::FdfNamedPage::* form_data::AddedPage::* form_data::AddedTemplate::*
cross form_data::UnplacedPage::* form_data::PagePlace form_data::PageError FieldEvent::* FlagChange::*
cross IconFit::* form_detect::* Page::detected_fields DocumentEditor::fields DocumentEditor::formatted_value
cross DocumentEditor::keystroke DocumentEditor::recalculate Recalculation RadioButton WidgetDefect
leave form_data::FdfObject::document refused
# What those say with.
cross SkippedWidget form_data::FormData
script forms

area save_options
step SU-12.9
cross DocumentEditor::check_save DocumentEditor::check_decrypt DocumentEditor::note_encrypted_source
cross DocumentBuilder::holds_encrypted SaveRefusal::* DocumentEditor::set_viewer_preferences AppendError
cross AppendOptions Appended::* Document::viewer_preferences DocumentEditor::save_update Duplex
cross EnforcedPreference NonFullScreenPageMode PrintScaling ReadingDirection ViewerPreferences::* write::*
cross Patch::* PatchFallback::*
leave write::ContentOutcome SU-12.60
leave write::ContentPolicy SU-12.60
leave write::ContentReport SU-12.60
leave write::ExternalFile SU-12.60
leave write::ExternalFiles SU-12.60
leave write::ExternalRefusal SU-12.60
leave write::ExternalReport SU-12.60
leave write::ExternalStreams SU-12.60
leave write::FilterReport SU-12.60
leave write::InternalisedStream SU-12.60
leave write::KeptStream SU-12.60
leave write::KeptStreamReason SU-12.60
leave write::LeftExternal SU-12.60
leave write::MinifiedStream SU-12.60
leave write::Standard14Outcome SU-12.60
leave write::Standard14Programs SU-12.60
leave write::Type1Programs SU-12.60
cross SubsetOutcome::removed SubsetOutcome::report
cross WriteOptions::normalised FileIdentifier::STATIC
cross LegacyEncryption::* LegacyCipher::* LegacyPasswordError EncryptionWeakness
script save-options

area openers
step SU-12.18
cross Document::open_with Document::sniff FromHtml::* Document::open_markdown fb2::* HtmlBox::* HtmlBoxError
cross HtmlError HtmlReport::* HtmlTree::* HtmlNode HtmlTreeError LaidHtml::* OpenOptions::* PageBox::*
cross Standalone markdown::* standalone::* Document::open_streaming_with
leave LaidHtml::elements refused
leave standalone::TranslationDefect SU-12.42
# What those say with.
cross PlacedElement
cross BuildFeature::* DocumentHandler GzipRefusal GzipError MAX_GUNZIPPED_BYTES MAX_GZIP_NESTING Document::gzip_layers
cross Document::handled_by standalone::MAX_PROLOG_BYTES Document::open_text MAX_TEXT_CHARACTERS
cross Document::open_mail MAX_MAIL_NESTING MAX_MAIL_PARTS Typography LineBreaking
# Files that are read and not opened as documents.
cross mobi::* ofd::*
script openers mobipocket fixed-layout
object mobi::MobiBook
object mobi::ExthRecord
object ofd::OfdPage

area security_handlers
step SU-12.18
cross SecurityHandler EncryptedItem EncryptedKind EncryptionDictionary::* EncryptionEntry EncryptionEntryValue
cross HandlerFault HostKey::* Unlocked wrapper::* Document::encrypted_payload EncryptedPayload PayloadEncryption::*
cross DocumentEditor::attach_encrypted_payload CosDocument::unlock_with
script security-handlers


area page_marks
step SU-12.56
cross toc::* pagination::* bates::* watermark::* print_marks::* DocumentEditor::import_pages
cross DocumentEditor::shift_page_labels
leave pagination::PageSet SU-12.60
leave pagination::Parity SU-12.60
# What those say with.
cross Artwork::*
script page-marks

area content
step SU-12.62
cross content_filter::* clean::* outline_text::* recolour::* trim::*
leave content_filter::ContentEdits::* refused
leave content_filter::ContentFilter refused
leave content_filter::ContentOperation::* refused
leave content_filter::ContentState::* refused
leave content_filter::Pass::* refused
leave content_filter::Place::* refused
leave content_filter::page refused
# What those say with.
cross Paint
script content

area host_resources
step SU-12.65
cross epub::ocf::Ocf::host epub::ocf::Ocf::with_host HostResources::* ResourceProvider epub::route_with
cross DocumentEditor::external_streams DocumentEditor::external_specification
cross DocumentEditor::check_internalise DocumentEditor::internalise_stream layout_api::*
leave layout_api::Layout::stream_table refused
leave layout_api::Layout::stream_table_with refused
leave layout_api::TableStream::* refused
cross ResourceName::as_str
script host-resources

area actions
step SU-12.64
cross form_actions::* Action::subtype Document::actions_of Document::action_chain DocumentEditor::perform
cross DocumentEditor::reset_fields form_batch::*
cross Document::actions_at DocumentEditor::set_actions DocumentEditor::document_scripts
cross DocumentEditor::set_document_script DocumentEditor::remove_document_script
leave form_actions::Sender refused
leave form_actions::submission refused
# What those say with.
cross Action
script actions

area review
step SU-12.69
cross review::* form_data::AnnotationData::* form_data::AnnotationExport form_data::AnnotationImport
cross form_data::AnnotationRefusal form_data::ExchangedAnnotation form_data::ExportedAnnotations
cross form_data::ImportOutcome form_data::ImportedAnnotation form_data::KnownAnnotations
cross form_data::RefusedAnnotation form_data::export_annotations form_data::import_annotations
cross form_data::read_fdf_annotations form_data::read_fdf_annotations_with_password
script review

area spelling
step SU-12.75
cross rich_text::* spelling::*
# What those say with.
cross AnnotationText
script spelling

area media
step SU-12.76
cross media::* Page::media Document::media Document::rendition Document::renditions Document::sound
cross Document::rich_media
script media

area commands
step SU-12.41
cross CommandKind::*
script commands

carried Tag all
carried TrustAnchors all
made NewOutputIntent new subtype output_condition_identifier
made TimestampVerdict new stamps

area associated_files
step SU-12.5
cross PageBuilder::begin_associated_files PageBuilder::end_associated_files DocumentBuilder::associate_file
cross PageBuilder::associate_file DocumentBuilder::add_form_with_files
cross DocumentBuilder::associate_file_with_structure PageBuilder::associate_file_with_link
cross Document::associated_files_of Document::structure_associated_files Page::annotation_associated_files
cross Page::marked_content_associated_files PageBuilder::output_intent PageBuilder::link_for
cross Document::associated_files Document::output_intents Document::extensions DeveloperExtension::*
cross DocumentBuilder::declare_extension DocumentEditor::declare_extension FileRelationship::*
cross MAX_ASSOCIATED_FILE_BYTES MAX_OUTPUT_INTENT_BYTES MarkedContentFileList MarkedContentFiles
cross NewAssociatedFile::* NewOutputIntent::* OutputIntent Page::associated_files Page::output_intents
cross PageBuilder::link DocumentEditor::associate_file DocumentEditor::remove_associated_file
cross AssociateError::* FileHolder::* DocumentBuilder::add_image_with_files ProfileReference::* MixingHints::*
cross Solidity DotGain NewSpectralData SpectralData
leave FileRelationship SU-12.22
script associated-files

area finishing
step SU-12.6
cross DocumentBuilder::finish_reporting EmbeddedWhole::* SinkRefusal::* DocumentBuilder::dangling_destinations
cross DocumentBuilder::archival DocumentBuilder::profile DocumentBuilder::refusals
cross DocumentBuilder::archival_refusal DocumentBuilder::finish_archival ArchivalLevel::* ArchivalPart::*
cross ArchivalProfile ArchivalRefusal::* SubsetRefusal DocumentBuilder::stream_by_parts
cross DocumentBuilder::take_written
leave ArchivalRefusal SU-12.34
script finishing

area stamping
step SU-12.12
cross DocumentEditor::stamp DocumentEditor::add_resource DocumentEditor::add_form
cross DocumentEditor::import_page_as_form DocumentEditor::import_pages_as_forms DocumentEditor::stamp_marked
cross DocumentEditor::page_forms DocumentEditor::restamp DocumentEditor::unstamp
cross DocumentEditor::delete_unreached PageForm Stamps::* DocumentBuilder::add_placed_page Page::images
cross PageImage::* ImagePath FormXObject ImageMask ImageSpace::* Page::images_counted ImageOpacity::*
cross Page::image_file Page::image_files ImageFile::* ImageFileKind::* ImageFileRefusal::* NotCarried::*
cross Document::image_samples ImageSamples::* DocumentEditor::add_image DocumentEditor::import_shown_pages
cross DocumentBuilder::clear_placed_pages
leave Stamps::builder refused
leave Stamps::draw refused
script stamping

area tagged_writing
step SU-12.13
cross Tag::table Tag::list ListAttributes::* ListNumbering::* Tag::namespace Tag::namespace_attribute
cross NamespaceAttributes::* Tag::associated_file PageBuilder::continue_at DocumentBuilder::map_role_in
cross DocumentBuilder::add_namespace DocumentBuilder::duplicate_element_ids DocumentBuilder::end_elements
cross LayoutWritingMode::* MATHML_NAMESPACE NamespaceId PDF_1_7_NAMESPACE PDF_2_0_NAMESPACE
cross PageBuilder::begin_stated PageBuilder::end_stated TableAttributes::* TableScope::* Tag::actual_text
cross Tag::alt Tag::expansion Tag::id Tag::keyed Tag::kind Tag::lang Tag::title Tag::unlinked
cross Tag::writing_mode is_language_tag is_standard_namespace Tag::keep_empty
leave ListAttributes SU-12.22
leave ListNumbering SU-12.22
leave NamespaceAttributes SU-12.22
leave TableAttributes SU-12.22
leave TableScope SU-12.22
script tagged-writing

area signatures
step SU-12.14
cross Signature::modifications Anchor AuthorityCertificate Certification::* Change CoverageDefect
cross DigestAlgorithm::* Document::certification FieldLock::* Modification Modifications::* Signature::cms
cross Signature::digest SignatureWarning SignerDescription SubFilter::* Touched TrustAnchors::is_empty
cross TrustAnchors::len Unchecked Chain CmsState DocumentDigest SignatureCheck Coverage Weakness
cross Verdict::is_trusted Document::signatures Document::verify_signatures
cross verdict::MAX_SIGNATURE_WORK_MULTIPLE signature::clear signature::clear_certification
cross signature::ClearedSignature signature::ClearSignatureError signature::UsageRight::* signature::UsageRights
cross signature::IgnoredRight
# What those say with.
cross Signature Stamped TimestampVerdict Verdict
script signature-reading

area outputs
step SU-12.19
cross Page::to_svg SvgOptions::* Svg::* SvgWarning::* Rasterised::* Page::display_list_for
cross Page::display_list_with DisplayList::* Page::render_progressively ProgressiveRender::* Progress::*
cross ImageRecoding::* ImageOutcome::* ImageReport::* JpegTables::* JpegPreset::* MAX_SVG_BYTES
cross Page::vector_data VectorOptions::* VectorPage::* PathItem::* ItemKind::* VectorScope::* VectorWarning::*
cross MAX_VECTOR_BYTES Drawing::* DRAWING_PADDING FRAME_SHARE LineCap::* LineJoin::* ColorFamily::*
cross GroupSpace::* PwgRaster::* PwgPage::* PwgType::* PwgColorSpace PwgEdge PwgError PwgImageBox PwgMediaPosition
cross PwgOrientation PwgQuality PwgSheetBack PwgSides PwgVendor PwgWhen
cross Page::trace TraceOptions TRACE_FORMAT_VERSION
made PwgPage new samples feed_resolution
leave DisplayList SU-12.7
leave ImageRecoding SU-12.60
leave ImageOutcome SU-12.60
leave ImageReport SU-12.60
leave JpegTables SU-12.60
leave LineCap SU-12.34
leave LineJoin SU-12.34
leave ColorFamily SU-12.54
leave DisplayList::render_into refused
script outputs

area validation
step SU-12.20
cross Document::validate_pdfa Document::validate_pdfua Document::validate_pdfx PdfAVerdict::* PdfACoverage::*
cross PdfARuleGroup::* PdfUaVerdict::* PdfUaCoverage::* PdfUaAbstention::* PdfUaAbstentionClass::* PdfUaGap::*
cross PdfUaPart::* PdfXVerdict::* PdfXCoverage::* PdfXAbstention::* PdfXAbstentionClass::* PdfXClaim::*
cross PdfXFlavour::* PdfXGap::* ConformanceFinding::* Clause Document::validate_pdfa_with
cross Document::validate_pdfua_with Document::validate_pdfx_with FindingKind Flavour Level::* PDFA_STAGED
cross PDFUA_STAGED PDFUA_UNDECIDABLE PDFX_STAGED PDFX_UNREAD Part::* StagedRule
cross Document::validate_pdfa_counted Document::validate_pdfua_counted Document::validate_pdfx_counted
cross Unreached UnreachedPart MAX_JUDGED_MULTIPLE
script validation

area search
step SU-12.21
cross redact::* TextPage::search TextPage::search_with SearchOptions::* TextPage::folded_pieces
cross TextLine::span_quad Document::search DocumentSearch::* DocumentSearchOptions::* SearchHit::* HitPlace::*
cross PageQuads::* SearchPosition::* SearchSources::* AttachmentText::* Unsearched::* UnsearchedReason::*
cross HIT_CONTEXT MAX_ATTACHMENT_DEPTH MAX_ATTACHMENT_BYTES MAX_SEARCHED_ATTACHMENTS TextPage::search_counted
cross SearchPattern::* PatternError::* PatternErrorKind Syntax ClassMember Shorthand Assertion
cross MAX_PATTERN_BYTES MAX_PATTERN_NESTING MAX_PATTERN_REPETITION Page::detected_links DetectedLink::*
cross DetectedLinkKind MAX_PATTERN_STATES TextIndex::* IndexOptions::* IndexError::* DocumentId::* Posting::*
cross IndexedWord::* MAX_DOCUMENT_WORDS create_links LinkOutcome::* Query::* QueryError::* IndexHit::*
cross HitWord::* MAX_PROXIMITY MAX_EDIT_DISTANCE TextPage::search_pattern TextPage::search_pattern_counted
script search redaction

area structure_edits
step SU-12.24
cross structure_edit::*
script structure-edits

area limits
step SU-12.24
cross Document::limits DocumentLimits::* ObjectLimits::* ModelLimits::* ScriptLimits::* ImageLimits::* ColourLimits::*
cross ContentLimits::* DrawingLimits::* FormatLimits::* ArchiveLimits::* ReadingLimits::*
cross SearchLimits::* ArtworkLimits::* LimitRefusal
script limits

area writers
step SU-12.24
cross PageWriter::* OutputFormat::* OutputOptions OutputPart OutputWarning::* OutputError::*
script writers

area accessible_html
step SU-12.24
cross Document::accessible_html AccessibleHtml AccessibleHtmlOptions AccessibleHtmlWarning AccessibleHtmlError
cross MAX_ACCESSIBLE_PICTURE_BYTES
script accessible-html

area patterns
step SU-12.21
cross Document::patterns Page::patterns patterns::*
script patterns

area render_parts
step SU-12.23
cross Page::render_form Page::render_annotation Page::render_annotation_appearance Page::annotation_text
cross RenderPartError::* NotDrawn::* Document::layers Document::layers_in OptionalGroup::*
cross Document::layer_configurations LayerConfiguration::* Document::layer_tree LayerTree::* LayerNode::*
cross SubsetReport::* subset::*
leave SubsetReport SU-12.60
leave subset::Apart SU-12.60
leave subset::ApartReason SU-12.60
leave subset::DroppedProgram SU-12.60
leave subset::Joined SU-12.60
leave subset::KeptProgram SU-12.60
leave subset::KeptReason SU-12.60
leave subset::Standard14Report SU-12.60
leave subset::Type1CffRefusal SU-12.60
leave subset::Unconverted SU-12.60
leave subset::UnconvertedReason SU-12.60
leave subset::UnionRefusal SU-12.60
script render-parts

area barcodes
step SU-12.50a
cross barcode::*
script barcodes
