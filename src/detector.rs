use crate::convert::{
    is_pre_vowel, is_tone, is_upper_lower_vowel, is_valid_thai_orthography, LayoutTable, Target,
};
use std::{
    collections::HashSet,
    sync::OnceLock,
};
use windows::{
    core::{w, PCWSTR},
    Win32::{Globalization::*, System::Com::*},
};

const TH_WORDS_RAW: &str = "
แล้ว สวัสดี ครับ ค่ะ คะ จ้า จ้ะ นะ นะครับ นะคะ ขอบคุณ ขอโทษ ใช่ ไม่ ได้ เป็น มี ที่ และ ของ การ ให้ ไป มา
เรา คุณ ผม ฉัน เขา เธอ มัน พวกเรา พวกเขา ตัวเอง ใน กับ จะ นี้ นั้น โน้น นี่ นั่น โน่น ทุก คน อัน ตัว ชิ้น
ทำ งาน ทำงาน วันนี้ พรุ่งนี้ เมื่อวาน มะรืน เช้า สาย เที่ยง บ่าย เย็น ค่ำ คืน ดึก ตอนนี้ เดี๋ยว เดี๋ยวนี้ เมื่อกี้
รัก ชอบ มาก น้อย ดี เก่ง สวย หล่อ น่ารัก อยาก เรียน รู้ เรื่อง ภาษา ไทย อังกฤษ จีน ญี่ปุ่น เกาหลี
อะไร ทำไม อย่างไร ยังไง เท่าไหร่ แค่ไหน เมื่อไหร่ อยู่ ไหน ที่ไหน หรือ เพราะ แต่ ถ้า หาก ก็ ยัง ต้อง ควร อาจ คง
อีก ด้วย กัน เหมือน ต่าง เลย จริง จริงๆ แน่นอน อาจจะ บางที คอมพิวเตอร์ โทรศัพท์ มือถือ หน้าจอ แป้นพิมพ์ คีย์บอร์ด
ทดสอบ ลอง พิมพ์ ผิด ถูก แก้ แก้ไข เปลี่ยน สลับ อัตโนมัติ โปรแกรม ระบบ หน้าต่าง ตั้งค่า คีย์ลัด ปุ่ม ประโยค ข้อความ
คำ ตัวอักษร เว้นวรรค บรรทัด เปิด ปิด เริ่ม หยุด พัก ใช้ ใช้งาน บันทึก ลบ เพิ่ม ค้นหา เลือก ตกลง ยกเลิก ยืนยัน
ส่ง รับ อ่าน เขียน ฟัง พูด ดู เห็น มอง หา เจอ พบ รอ สักครู่ แป๊บ แป๊บนึง ช่วย กรุณา โปรด แจ้ง เตือน
กิน ทาน ดื่ม ข้าว น้ำ กาแฟ ชา นม ขนม ผลไม้ หิว อิ่ม อร่อย นอน ตื่น พักผ่อน อาบน้ำ แต่งตัว ออก เดิน วิ่ง ขับรถ
บ้าน ห้อง ที่ทำงาน บริษัท โรงเรียน มหาวิทยาลัย ร้าน ตลาด ห้าง โรงพยาบาล ธนาคาร สนามบิน โรงแรม
ซื้อ ขาย สั่ง สั่งซื้อ สินค้า ของใช้ ราคา บาท สตางค์ แพง ถูก ลดราคา โปรโมชั่น ฟรี จ่าย ชำระ โอน เงิน สด บัญชี
ใบเสร็จ บิล ภาษี ลูกค้า ผู้ใช้ บริการ ติดต่อ สอบถาม ข้อมูล รายละเอียด เอกสาร ไฟล์ โฟลเดอร์ รูป รูปภาพ วิดีโอ เสียง
เพลง หนัง เกม ข่าว บทความ ลิงก์ เว็บ เว็บไซต์ อีเมล รหัส รหัสผ่าน เข้าสู่ระบบ ออกจากระบบ สมัคร ลงทะเบียน
อัปเดต ดาวน์โหลด อัปโหลด ติดตั้ง ถอนการติดตั้ง ปัญหา บั๊ก ข้อผิดพลาด สำเร็จ ล้มเหลว พร้อม เสร็จ เรียบร้อย
พ่อ แม่ พี่ น้อง เพื่อน แฟน ลูก หลาน ลุง ป้า น้า อา ปู่ ย่า ตา ยาย ครู อาจารย์ หมอ พยาบาล ตำรวจ
วัน จันทร์ อังคาร พุธ พฤหัส พฤหัสบดี ศุกร์ เสาร์ อาทิตย์ เดือน มกราคม กุมภาพันธ์ มีนาคม เมษายน พฤษภาคม
มิถุนายน กรกฎาคม สิงหาคม กันยายน ตุลาคม พฤศจิกายน ธันวาคม ปี ชั่วโมง นาที วินาที
หนึ่ง สอง สาม สี่ ห้า หก เจ็ด แปด เก้า สิบ ร้อย พัน หมื่น แสน ล้าน ศูนย์ ครึ่ง ทั้งหมด บาง ส่วน หลาย
บน ล่าง ซ้าย ขวา หน้า หลัง กลาง ข้าง นอก ใน ใกล้ ไกล สูง ต่ำ ใหญ่ เล็ก กว้าง แคบ ยาว สั้น หนา บาง
หนัก เบา เร็ว ช้า ใหม่ เก่า ร้อน เย็น อุ่น แห้ง เปียก สะอาด สกปรก สว่าง มืด ดัง เบา ยาก ง่าย สบาย เหนื่อย
ง่วง เหงา เศร้า ดีใจ เสียใจ โกรธ กลัว ตกใจ ห่วง คิด คิดถึง เข้าใจ จำ ลืม เชื่อ หวัง ฝัน ตั้งใจ พยายาม
บอก เล่า ถาม ตอบ เรียก เชิญ ชวน แนะนำ อธิบาย สรุป ตรวจ ตรวจสอบ ทบทวน เปรียบเทียบ จัดการ ดูแล
เดินทาง เที่ยว ท่องเที่ยว กรุงเทพ เชียงใหม่ ภูเก็ต พัทยา หัวหิน ขอนแก่น โคราช หาดใหญ่
กางเกง เสื้อ รองเท้า กระเป๋า หมวก แว่น นาฬิกา โต๊ะ เก้าอี้ เตียง ประตู หน้าต่าง ไฟ พัดลม แอร์ ตู้เย็น
รถ รถยนต์ มอเตอร์ไซค์ รถไฟ รถไฟฟ้า เครื่องบิน เรือ ถนน ซอย แยก สะพาน ป้าย ที่จอดรถ
ประชุม นัด นัดหมาย งานเลี้ยง วันเกิด ของขวัญ ยินดี โชคดี สู้ สู้ๆ เดินหน้า ต่อ ต่อไป ก่อน ทีหลัง
ทำ นา รก หน อก อด สด กด ลด มด นก ยก ตก ขา มา หา พา ลา ยา อา กา ทา ชา สี ผี ตี ที ปู หู งู ชู ถู
ใจ ใบ ใส ใย ไว ไอ ขอ คอ พอ หอ จอ กอ ตอ บอ ซอ งอ คง ลง จง วง ชง ถุง ลุง มุง
";

const EN_WORDS_RAW: &str = "
a an the and or but if so as at by do go he in is it me my no of on to up us we am be
all any are ask bad big box boy buy can car cat cow cry cup cut day did dog dry ear eat end eye far few
fly for fun get got guy had has hat her him his hit hot how job key kid law lay led let lie lot low mad
Man map may men met mix mom mud net new nod nor not now nut odd off old one our out own pay pen per pet
pie pig pin pit pop pot Pro put ran raw red rid row run sad sat saw say sea see set she shy sin sit six
sky son sun tax tea ten the tie tip top toy try two use van via war was way web wet who why win won yes
yet you zoo
able about above accept access account across act action active actual add address admin advance after again
against age agent agree ahead air alarm album allow almost alone along already also alter always among amount
analysis ancient anger angle animal answer anyone anything anywhere apart appeal appear apple apply approach
area argue arm around LAlt RAlt arrive art article artist aside ask aspect assert assign assist assume attack
attempt attend attention attitude attract audio author auto available average avoid awake award aware away
baby back background bad balance ball band bank bar base basic basis basket batch battle beach bean bear beat
beautiful became because become bed before began begin behavior behind being belief believe bell belong below
bench bend benefit beside best better between beyond big bill bind bird birth bit black blade blame blank
blind block blood blow blue board boat body boil bold bomb bond bone book boom boost boot border born borrow
boss both bother bottle bottom bound bowl brain branch brand bread break breath brick bridge brief bright
bring broad broken brother brown brush budget build building bullet bunch burden burn burst bus busy button
buyer cabin cable cake calculate call calm camera camp campaign campus cancel cancer candidate capable capacity
capital captain capture car carbon card care career careful cargo carpet carry case cash cast catch category
cause cell center central century certain chain chair challenge chamber champion chance change channel chapter
character charge charity chart chase cheap check cheek cheese chef chemical chest chicken chief child choice
choose church cigarette circle citizen city civil claim class classic classroom clean clear client climate
climb clock close closed closer cloth clothes cloud club clue coach coal coast coat code coffee coin cold
collapse collar collect collection college color column combination combine come comfort command comment
commercial commission commit common communicate community company compare compete complain complete complex
component compose computer concept concern concert conclude concrete condition conduct conference confidence
confirm conflict confuse connect connection conscious consensus consequence consider consist constant
construct contact contain content contest context continue contract contrast contribute control convert cook
cookie cool copy core corner correct cost could count counter country county couple course court cousin cover
crack craft crash crazy cream create creation creative creature credit crew crime crisis criteria critic
critical crop cross crowd crucial cry cultural culture cup curious current cursor custom customer cut cycle
daily damage dance danger dangerous dare dark data database date daughter dawn dead deal dealer dear death
debate debt decade decide decision deck declare decline decorate decrease deep deeply deer defeat defend
defendant defense deficit define definitely definition degree delay deliver delivery demand democracy
demonstrate deny department depend dependent Depending deploy deposit depression depth derive describe
description desert deserve design designer desire desk desperate despite destroy destruction detail detailed
detect developer device devote dialog die diet differ difference different differently difficult difficulty
dig digital dimension dining dinner direct direction directly director dirt dirty disable disagree disappear
disaster discipline discourse discover discovery discrimination discuss discussion disease dish disk dismiss
disorder display dispute distance distant distinct distinction distinguish distribute distribution district
diverse diversity divide division dna document doctor does dollar domestic dominant dominate donate double
doubt down downtown draft drag drama dramatic dramatically draw drawing dream dress drink drive driver drop
drug dry due during dust duty each eager early earn earth ease easily east eastern easy eat economic economics
economist economy edge edit edition editor educate education educational effect effective effectively
efficiency efficient effort egg eight either elderly elect election electric electricity electronic element
eliminate elite else elsewhere email embrace emerge emergency emission emotion emotional emphasis emphasize
employ employee employer employment empty enable encounter encourage end enemy energy enforcement engage
engine engineer engineering english enhance enjoy enormous enough ensure enter enterprise entertainment entire
entirely entrance entry environment environmental episode equal equally equipment era error escape especially
essay essential essentially establish establishment estate estimate etc ethics ethnic european evaluate
evaluation even evening event eventually ever every everybody everyday everyone everything everywhere evidence
evolution evolve exact exactly examination examine example exceed excellent except exception exchange exciting
exclude excuse execute exercise exhibit exhibition exist existence existing expand expansion expect expectation
expense expensive experience experiment expert explain explanation explode explore explosion export expose
exposure express expression extend extension extensive extent external extra extraordinary extreme extremely
face facility fact factor factory fail failure fair fairly faith fall false familiar family famous fan fancy
fantastic far farm farmer fashion fast fat fate father fault favor favorite fear feature federal fee feed
feel feeling fellow female fence few fiber fiction field fifteen fifth fifty fight fighter fighting figure
file fill film final finally finance financial find finding fine finger finish fire firm first fish fishing
fit fitness five fix flag flame flat flavor flee flesh flight float floor flow flower fly focus folk follow
following food foot football force foreign forest forever forget form formal formation former formula forth
fortune forward found foundation founder four fourth frame framework free freedom freeze french frequency
frequent frequently fresh friend friendly friendship from front fruit frustration fuel full fully fun function
fund fundamental funding funeral funny furniture furthermore future gain galaxy gallery game gang gap garage
garden garlic gas gate gather gay gaze gear gender gene general generally generate generation genetic gentleman
gently german gesture ghost giant gift gifted girl girlfriend give given glad glance glass global glove goal
god gold golden golf good government governor grab grade gradually graduate grain grand grandfather grandmother
grant grass grave gray great greatest green grocery ground group grow growing growth guarantee guard guess
guest guide guideline guilty gun guy habit hair half hall hand handful handle hang happen happy hard hardly
hat hate have head headline headquarters health healthy hear hearing heart heat heaven heavily heavy heel
height hello help helpful hence her here heritage hero hey hide high highlight highly highway hill him himself
hip hire his historian historic historical history hit hold hole holiday holy home homeless honest honey honor
hook hope horizon horror horse hospital host hot hotel hour house household housing how however huge human
humor hundred hungry hunter hunting hurt husband hypothesis ice idea ideal identification identify identity ie
ignore ill illegal illness illustrate image imagination imagine immediate immediately immigrant immigration
impact implement implication imply importance important impose impossible impress impression impressive
improve improvement incentive incident include including income incorporate increase increased increasing
increasingly incredible indeed independence independent index indian indicate indication individual industrial
industry infant infection inflation influence inform information ingredient initial initially initiative injury
inner innocent input inquiry inside insight insist inspire install instance instead institution institutional
instruction instructor instrument insurance intellectual intelligence intend intense intensity intention
interaction interest interested interesting internal international internet interpret interpretation
intervention interview into introduce introduction invasion invest investigate investigation investigator
investment investor invite involve involved involvement iraqi irish iron islamic island israeli issue italian
item its itself jacket jail japanese jet jew jewish job join joint joke journal journalist journey joy judge
judgment juice jump junior jury just justice justify keep key kick kid kill killer killing kind king kiss
kitchen knee knife knock know knowledge lab label labor laboratory lack lady lake land landscape language lap
large largely last late later latin latter laugh launch law lawn lawsuit lawyer lay layer lead leader
leadership leading leaf league lean learn learning least leather leave lebanese left leg legal legend
legislation legitimate lemon length less lesson let letter level liberal library license lie life lifestyle
lifetime lift light like likely limit limitation limited line link lip list listen literally literary
literature little live living load loan local locate location lock long look loose lose loss lost lot lots
loud love lovely lover low lower luck lucky lunch lung machine mad magazine magic mail main mainly maintain
maintenance major majority make maker makeup male mall manage management manager manner manufacturer
manufacturing many map margin mark market marketing marriage married marry mask mass massive master match
material math matter may maybe mayor meal mean meaning meanwhile measure measurement meat mechanism media
medical medication medicine medium meet meeting member membership memory mental mention menu mere merely mess
message metal meter method mexican middle might military milk million mind mine minister ministry minor
minority minute miracle mirror miss missile mission mistake mix mixture mm mode model moderate modern modest
mom moment money monitor monkey month mood moon moral more moreover morning mortgage most mostly mother motion
motivation motor mount mountain mouse mouth move movement movie mr mrs ms multiple murder muscle museum music
musical musician muslim must mutual my myself mystery myth naked name narrative narrow nation national native
natural naturally nature near nearby nearly neat necessarily necessary neck need negative negotiate
negotiation neighbor neighborhood neither nerve nervous net network never nevertheless new newly news
newspaper next nice night nine nobody nod noise nomination none nonetheless nor normal normally north northern
nose not note nothing notice notion novel now nowhere nuclear number numerous nurse nut object objective
obligation observation observe observer obtain obvious obviously occasion occasionally occupation occupy occur
ocean odd odds of off offense offensive offer office officer official often oh oil ok okay old olympic on once
one ongoing onion online only onto open opening operate operating operation operator opinion opponent
opportunity oppose opposite opposition option or orange order ordinary organic organization organize
orientation origin original originally other others otherwise ought our ourselves out outcome outdoor outer
outfit outlet output outside oven over overall overcome overlook owe own owner pace pack package page pain
painful paint painter painting pair pale palestinian palm pan panel pant paper parent park parking part
participant participate participation particular particularly partly partner partnership party pass passage
passenger passion past patch path patient pattern pause pay payment pc peace peak peer penalty pending people
pepper per perceive percentage perception perfect perfectly perform performance perhaps period permanent
permission permit person personal personality personally personnel perspective persuade pet phase phenomenon
philosophy phone photo photograph photographer phrase physical physically physician piano pick picture pie
piece pile pilot pine pink pipe pitch place plan plane planet planning plant plastic plate platform play
player please pleasure plenty plot plus pm pocket poem poet poetry point pole police policy political
politically politician politics poll pollution pool poor pop popular population porch port portion portrait
portray pose position positive possess possibility possible possibly post pot potato potential potentially
pound pour poverty powder power powerful practical practice pray prayer precisely predict prefer preference
pregnancy pregnant preparation prepare prescription presence present presentation preserve president
presidential press pressure pretend pretty prevent previous previously price pride priest primarily primary
prime principal principle print prior priority prison prisoner privacy private probably problem procedure
proceed process produce producer product production profession professional professor profile profit program
progress project prominent promise promote prompt proof proper properly property proportion proposal propose
proposed prosecutor prospect protect protection protein protest proud prove provide provider province
provision psychological psychologist psychology public publicly publication publish publisher pull pulse pump
punch punishment purchase pure purpose pursue push put qualify quality quarter quarterback question quick
quickly quiet quietly quit quite quote race racial radical radio rail rain raise range rank rapid rapidly rare
rarely rate rather rating ratio raw reach react reaction read reader reading ready real reality realize really
reason reasonable recall receive recent recently recipe recognition recognize recommend recommendation record
recording recover recovery recruit red reduce reduction refer reference reflect reflection reform refugee
regard regarding regardless regime region regional register regular regularly regulate regulation reinforce
reject relate relation relationship relative relatively relax release relevant relief religion religious
remain remaining remark remember remind remote remove repeat repeatedly replace reply report reporter
represent representation representative republic republican request require requirement research researcher
resemble reservation resident resist resistance resolution resolve resort resource respect respond respondent
response responsibility responsible rest restaurant restore restriction result retain retire retirement return
reveal revenue review revolution rhythm rice rich rid ride rifle right ring rise risk river road rock role
roll romantic roof room root rope rose rough roughly round route routine row rub rule run running rural rush
russian rust sacred sad safe safety sake salad salary sale sales salt same sample sanction sand satellite
satisfaction satisfy sauce save saving say scale scan scared scenario schedule scheme scholar scholarship
school science scientific scientist scope score scream screen script sea search season seat second secret
secretary section sector secular secure security see seed seek seem segment seize seldom select selection self
sell senate senator send senior sense sensitive sentence separate sequence series serious seriously servant
serve service session set setting settle settlement seven several severe sex sexual shade shadow shake shall
shape share sharp she sheet shelf shell shelter shift shine ship shirt shit shock shoe shoot shooting shop
shopping shore short shortly shot should shoulder shout show shower shrug shut sick side sigh sight sign
signal significance significant significantly silence silent silver similar similarly simple simply sin since
sing singer single sink sir sister sit site situation six size ski skill skin sky slave sleep slice slide
slight slightly slip slow slowly small smart smell smile smoke smooth snap snow soいわゆる soccer social society
soft software soil solar soldier solid solution solve some somebody somehow someone something sometimes
somewhat somewhere son song soon sophisticated sorry sort soul sound soup source south southern soviet space
spanish speak speaker special specialist species specific specifically speech speed spend spending spin spirit
spiritual split spokesman sport spot spread spring square squeeze stability stable staff stage stair stake
stand standard star stare start state statement station statistics status stay steady steal steel step stick
still stir stock stomach stone stop storage store storm story straight strange stranger strategic strategy
stream street strength strengthen stress stretch strike string strip stroke strong strongly structure struggle
student studio study stuff stupid style subject submit subsequent substance substantial succeed success
successful successfully such sudden suddenly sue suffer sufficient sugar suggest suggestion suicide suit
summer summit sun super supply support supporter suppose supposed supreme sure surely surface surgery surprise
surprised surprising surprisingly surround survey survival survive survivor suspect sustain swear sweep sweet
swim swing switch symbol symptom system table tablespoon tactic tail take tale talent talk tall tank tap tape
target task taste tax taxpayer tea teach teacher teaching team tear teaspoon technical technique technology
teen teenager telephone telescope television tell temperature temporary ten tend tendency tennis tension tent
term terms terrible territory terror terrorism terrorist test testify testimony testing text than thank thanks
that the theater their them theme themselves then theory therapy there therefore these they thick thin thing
think thinking third thirty this those though thought thousand threat threaten three throat through throughout
throw thus ticket tie tight time tiny tip tire tired tissue title to tobacco today toe together tomato
tomorrow tone tongue tonight too tool tooth top topic toss total totally touch tough tour tourist tournament
toward towards tower town toy trace track trade tradition traditional traffic tragedy trail train training
transfer transform transformation transition translate transportation travel treat treatment treaty tree
tremendous trend trial tribe trick trip troop trouble truck true truly trust truth try tube tunnel turn tv
twelve twenty twice twin two type typical typically ugly ultimate ultimately unable uncle under undergo
understand understanding unfortunately uniform union unique unit united universal universe university unknown
unless unlike unlikely until unusual up upon upper urban urge us use used useful user usual usually utility
vacation valley valuable value variable variation variety various vast vegetable vehicle venture version
versus very vessel veteran via victim victory video view viewer village violate violation violence violent
virtually virtue virus visible vision visit visitor visual vital voice volume volunteer vote voter vs
vulnerable wage wait wake walk wall wander want war warm warn warning wash waste watch water wave way we weak
wealth wealthy weapon wear weather wedding week weekend weekly weigh weight welcome welfare well west western
wet what whatever wheel when whenever where whereas whether which while whisper white who whole whom whose why
wide widely widespread wife wild will willing win wind window windows wine wing winner winter wipe wire wisdom
wise wish with within without witness woman wonder wonderful wood wooden word work worker working works
workshop world worried worry worth would wound wrap write writer writing wrong yard yeah year yell yellow yes
yesterday yet yield you young your yours yourself youth zone
api app apps arg args async await backend bool branch bug build byte bytes cache callback cargo char chat
chrome cli click clipboard clone cloud cmd code commit compile config console const container context copy
cpu crate css ctrl curl cursor custom debug default delete deploy dev dict diff dir discord docker dom
download dto edge elem enum env err error esc event exe exec export ext false fetch figma file files filter
fn folder font form format frontend func function git github gitlab golang gpu graphql gui hash header height
href html http https icon idx image img impl import index info init inline input insert int interface io ipad
iphone iter java javascript join jpg json jwt key keycode keys kotlin kubernetes label lan layout left len
let lib line linux lint list llvm localhost lock log login logout loop mac macos main malloc map markdown
master max mem memory merge meta method min mkdir ml modal module mouse move msg mut mysql npm null num
number nvim obj object offset ok ollama open opt option orm os output overlay pack package pad page param
params parse parser pass password paste patch path pdf perf permission pg php pixel pkg platform plugin png
pnpm pointer poll pop port postgres post powershell prefix prev print printf priv proc process prod profile
 promise prop props proto proxy pub pull push python query queue quit ram rand range raw react read readonly
reboot rect redis ref regex register release reload remote remove render repo req request res reset resize
resp response restart result ret return rev rgb right rom root route router row rpc run runtime rust safari
save scale schema scope script sdk search sec secret section sed select self send serde server session set
setup sh sha shell shift shortcut show sig sign signin signup size slack sleep slice socket sort source span
split sql sqlite src ssh ssl stack stage start stat state static status std stderr stdin stdout step stop str
stream string struct style sub submit sudo svg swift sync sys tab table tag tail target task tcp team teams
 telegram temp template term terminal test tests text textarea ThaiFlip theme thread threads tick time timeout
timer title tmp todo token toml tool toolbar tooltip top trace trait trans transform tree trigger trim true
ts tsx tuple type types typescript ubuntu ui uint u8 u16 u32 u64 usize undo union unix unload unlock Unsafe
unzip update upgrade upload uri url usb user users utf8 util utils uuid ux val valid validate value values
var vec vector ver verify version video view vim virtual Vite vlan vm void vpn vscode vue wait warn warning
wasm watch web webkit webpack websocket width win window windows wire word worker workflow write ws xml yaml
yarn yml zip zoom
ais dtac scb kbank ktb bbl ttb gsb shopee lazada tiktok grab bolt line insta ig fb yt dm otp pin qr atm ems
cod vat kpi roi ceo cto cfo coo hr pr qa qc apk ipa iso rom mod fps rpg mmo afk gg ez wp lol lmao omg idk
imo tbh btw fyi asap diy faq vip mini max plus ultra wifi sim esim gps led oled ssd hdd nvme ddr psu ups nas
bios uefi docx xlsx pptx
";

struct Vocab {
    th_words: HashSet<&'static str>,
    th_prefixes: HashSet<String>,
    en_words: HashSet<&'static str>,
    en_prefixes: HashSet<String>,
}

static VOCAB: OnceLock<Vocab> = OnceLock::new();

fn vocab() -> &'static Vocab {
    VOCAB.get_or_init(|| {
        let mut th_words = HashSet::new();
        let mut th_prefixes = HashSet::new();
        for w in TH_WORDS_RAW.split_whitespace() {
            th_words.insert(w);
            let mut acc = String::new();
            for c in w.chars() {
                acc.push(c);
                th_prefixes.insert(acc.clone());
            }
        }
        let mut en_words = HashSet::new();
        let mut en_prefixes = HashSet::new();
        for w in EN_WORDS_RAW.split_whitespace() {
            let leaked: &'static str = if w.chars().all(|c| c.is_ascii_lowercase()) {
                w
            } else {
                Box::leak(w.to_ascii_lowercase().into_boxed_str())
            };
            en_words.insert(leaked);
            let mut acc = String::new();
            for c in leaked.chars() {
                acc.push(c);
                en_prefixes.insert(acc.clone());
            }
        }
        Vocab {
            th_words,
            th_prefixes,
            en_words,
            en_prefixes,
        }
    })
}

fn lexical(word: &str, language: Target) -> Option<&str> {
    let word = word.trim();
    let word = word.trim_matches(|c: char| c.is_ascii_punctuation() && c != '\'' && c != '-');
    let valid = match language {
        Target::English => {
            word.chars().any(|c| c.is_ascii_alphabetic())
                && word
                    .chars()
                    .all(|c| c.is_ascii_alphabetic() || c == '\'' || c == '-')
        }
        Target::Thai => is_valid_thai_orthography(word, true),
    };
    valid.then_some(word)
}

pub fn is_known_english_fast(word: &str) -> bool {
    let word = word.trim().trim_matches(|c: char| {
        matches!(c, ',' | '.' | ';' | ':' | '!' | '?' | '"' | '(' | ')' | '[' | ']')
    });
    if word.is_empty() || !word.chars().all(|c| c.is_ascii_alphabetic() || c == '\'') {
        return false;
    }
    let lower = word.to_ascii_lowercase();
    let v = vocab();
    if v.en_words.contains(lower.as_str()) {
        return true;
    }
    if let Some(stem) = lower
        .strip_suffix("'s")
        .or_else(|| lower.strip_suffix("n't"))
        .or_else(|| lower.strip_suffix("'re"))
        .or_else(|| lower.strip_suffix("'ve"))
        .or_else(|| lower.strip_suffix("'ll"))
        .or_else(|| lower.strip_suffix("'d"))
        .or_else(|| lower.strip_suffix("'m"))
    {
        if !stem.is_empty() && v.en_words.contains(stem) {
            return true;
        }
    }
    for suffix in ["ing", "ers", "ies", "ied", "ed", "er", "es", "ly", "s"] {
        if let Some(stem) = lower.strip_suffix(suffix) {
            if stem.len() >= 3 {
                if v.en_words.contains(stem) {
                    return true;
                }
                if matches!(suffix, "ing" | "ed" | "er") {
                    let with_e = format!("{stem}e");
                    if v.en_words.contains(with_e.as_str()) {
                        return true;
                    }
                }
                if matches!(suffix, "ies" | "ied") {
                    let with_y = format!("{stem}y");
                    if v.en_words.contains(with_y.as_str()) {
                        return true;
                    }
                }
            }
        }
    }
    false
}

pub fn is_known_thai_compound(word: &str) -> bool {
    let word = word.trim();
    if word.is_empty() {
        return false;
    }
    let v = vocab();
    if v.th_words.contains(word) {
        return true;
    }
    let chars: Vec<char> = word.chars().collect();
    let n = chars.len();
    if n > 96 {
        return false;
    }
    let mut dp = vec![false; n + 1];
    dp[0] = true;
    for i in 0..n {
        if !dp[i] {
            continue;
        }
        let mut slice = String::new();
        for j in i..n.min(i + 18) {
            slice.push(chars[j]);
            if v.th_words.contains(slice.as_str()) {
                dp[j + 1] = true;
            }
        }
    }
    dp[n]
}

fn is_known_thai_prefix(word: &str) -> bool {
    let v = vocab();
    if v.th_prefixes.contains(word) || is_known_thai_compound(word) {
        return true;
    }
    // Check if word starts with a known Thai word followed by a valid Thai prefix
    let chars: Vec<char> = word.chars().collect();
    let mut head = String::new();
    for i in 0..chars.len().saturating_sub(1).min(16) {
        head.push(chars[i]);
        if head.chars().count() >= 2 && v.th_words.contains(head.as_str()) {
            let tail: String = chars[i + 1..].iter().collect();
            if v.th_prefixes.contains(&tail) || is_known_thai_compound(&tail) {
                return true;
            }
        }
    }
    false
}

fn is_known_english_prefix(word: &str) -> bool {
    if !word.chars().all(|c| c.is_ascii_alphabetic()) {
        return false;
    }
    let lower = word.to_ascii_lowercase();
    vocab().en_prefixes.contains(&lower) || is_known_english_fast(&lower)
}

fn has_thai_syllable_nucleus(th: &str) -> bool {
    if vocab().th_words.contains(th) {
        return true;
    }
    th.chars().any(|c| {
        is_pre_vowel(c)
            || is_upper_lower_vowel(c)
            || is_tone(c)
            || matches!(c, 'ะ' | 'า' | 'ำ' | '็' | '์' | 'ฤ' | 'ฦ' | 'อ' | 'ว')
    })
}

fn has_explicit_thai_vowel_or_tone(th: &str) -> bool {
    th.chars().any(|c| {
        is_pre_vowel(c)
            || is_upper_lower_vowel(c)
            || is_tone(c)
            || matches!(c, 'ะ' | 'า' | 'ำ' | '็' | '์')
    })
}

fn looks_like_code_or_url(raw: &str) -> bool {
    let raw = raw.trim();
    if raw.contains("://")
        || raw.starts_with("www.")
        || raw.contains('@')
        || raw.contains("..")
        || raw.contains("./")
        || raw.contains('\\')
        || raw.contains("--")
        || raw.contains('_')
    {
        return true;
    }
    if (raw.starts_with('-') || raw.starts_with('/'))
        && raw[1..].chars().all(|c| c.is_ascii_alphanumeric())
    {
        return true;
    }
    if let Some((_, ext)) = raw.rsplit_once('.') {
        let ext_lower = ext.to_ascii_lowercase();
        if matches!(
            ext_lower.as_str(),
            "com" | "net" | "org" | "co" | "th" | "io" | "ai" | "dev" | "app" | "gg" | "me"
                | "edu" | "gov" | "exe" | "dll" | "bat" | "cmd" | "ps1" | "sh" | "txt" | "log"
                | "md" | "csv" | "json" | "xml" | "yml" | "yaml" | "toml" | "ini" | "cfg"
                | "rs" | "py" | "js" | "ts" | "jsx" | "tsx" | "html" | "htm" | "css" | "sql"
                | "png" | "jpg" | "jpeg" | "gif" | "webp" | "svg" | "ico" | "pdf" | "doc"
                | "docx" | "xls" | "xlsx" | "ppt" | "pptx" | "zip" | "rar" | "7z" | "mp3" | "mp4"
        ) {
            return true;
        }
    }
    false
}

fn has_layout_non_alpha_key(raw: &str, layout: &LayoutTable) -> bool {
    raw.chars()
        .any(|c| layout.maps_non_alpha_to_thai_letter(c))
}

fn has_ascii_vowel(raw: &str) -> bool {
    raw.chars()
        .any(|c| matches!(c.to_ascii_lowercase(), 'a' | 'e' | 'i' | 'o' | 'u'))
}

fn preserve_edges(original: &str, converted_full: &str) -> String {
    let _ = original;
    converted_full.to_owned()
}

pub fn detect_boundary_for_layout(
    text: &str,
    layout: &LayoutTable,
) -> Option<(String, Target, i32)> {
    let (converted_full, target) = layout.convert(text)?;
    let core = text.trim();
    let converted = converted_full.trim();
    if core.chars().count() < 2 {
        return None;
    }
    match target {
        Target::English => {
            let clean_en = converted.trim_end_matches(['.', ',', '!', '?', ';', ':']);
            lexical(clean_en, Target::English)?;
            if !is_known_english_fast(clean_en) {
                return None;
            }
            if is_known_thai_compound(core) {
                return None;
            }
            Some((preserve_edges(text, &converted_full), Target::English, 100))
        }
        Target::Thai => {
            if looks_like_code_or_url(core) || is_known_english_fast(core) {
                return None;
            }
            let stripped_punct = core.trim_end_matches([';', ',', '.', '\'']);
            if !stripped_punct.is_empty()
                && stripped_punct != core
                && is_known_english_fast(stripped_punct)
            {
                return None;
            }
            if !is_valid_thai_orthography(converted, true) || !has_thai_syllable_nucleus(converted)
            {
                return None;
            }
            let non_alpha = has_layout_non_alpha_key(core, layout);
            let known_th = is_known_thai_compound(converted);
            if known_th {
                if !non_alpha && has_ascii_vowel(core) && core.chars().count() <= 3 {
                    return None;
                }
                return Some((preserve_edges(text, &converted_full), Target::Thai, 100));
            }
            if converted.chars().count() >= 4 && (non_alpha || !has_ascii_vowel(core)) {
                return Some((preserve_edges(text, &converted_full), Target::Thai, 50));
            }
            None
        }
    }
}

pub fn detect_live_for_layout(word: &str, layout: &LayoutTable) -> Option<(String, Target, i32)> {
    if word.is_empty() || word.chars().any(char::is_whitespace) {
        return None;
    }
    let char_len = word.chars().count();
    if char_len < 4 {
        return None;
    }
    let (converted, target) = layout.convert(word)?;
    match target {
        Target::English => {
            if !converted.chars().all(|c| c.is_ascii_alphabetic()) {
                return None;
            }
            if !is_known_english_fast(&converted) {
                return None;
            }
            if is_known_thai_prefix(word) {
                return None;
            }
            if is_valid_thai_orthography(word, false) && char_len < 5 {
                return None;
            }
            Some((converted, Target::English, 100))
        }
        Target::Thai => {
            if looks_like_code_or_url(word) || is_known_english_fast(word) {
                return None;
            }
            let non_alpha = has_layout_non_alpha_key(word, layout);
            if !non_alpha && is_known_english_prefix(word) {
                return None;
            }
            let stripped_punct = word.trim_end_matches([';', ',', '.', '\'']);
            if !stripped_punct.is_empty()
                && stripped_punct != word
                && is_known_english_fast(stripped_punct)
            {
                return None;
            }
            if !is_valid_thai_orthography(&converted, true)
                || !has_thai_syllable_nucleus(&converted)
            {
                return None;
            }
            if is_known_thai_compound(&converted) {
                return Some((converted, Target::Thai, 100));
            }
            if converted.chars().count() >= 5
                && has_explicit_thai_vowel_or_tone(&converted)
                && (non_alpha || !has_ascii_vowel(word))
            {
                return Some((converted, Target::Thai, 50));
            }
            None
        }
    }
}

pub fn detect_boundary_multi<'a>(
    text: &str,
    layouts: &'a [LayoutTable],
) -> Option<(String, Target, &'a LayoutTable)> {
    let mut best: Option<(String, Target, &'a LayoutTable, i32)> = None;
    for (idx, layout) in layouts.iter().enumerate() {
        if let Some((repl, tgt, base_score)) = detect_boundary_for_layout(text, layout) {
            let score = base_score + if idx == 0 { 10 } else { 0 };
            if best.as_ref().is_none_or(|b| score > b.3) {
                best = Some((repl, tgt, layout, score));
            }
        }
    }
    best.map(|(r, t, l, _)| (r, t, l))
}

pub fn detect_live_multi<'a>(
    word: &str,
    layouts: &'a [LayoutTable],
) -> Option<(String, Target, &'a LayoutTable)> {
    let mut best: Option<(String, Target, &'a LayoutTable, i32)> = None;
    for (idx, layout) in layouts.iter().enumerate() {
        if let Some((repl, tgt, base_score)) = detect_live_for_layout(word, layout) {
            let score = base_score + if idx == 0 { 10 } else { 0 };
            if best.as_ref().is_none_or(|b| score > b.3) {
                best = Some((repl, tgt, layout, score));
            }
        }
    }
    best.map(|(r, t, l, _)| (r, t, l))
}

pub fn manual_english_phrase<'a>(
    context: &'a str,
    layouts: &[LayoutTable],
    all_thai_layouts: bool,
) -> Option<(&'a str, String, LayoutTable)> {
    let before = context.trim_end_matches(' ');
    let builtins = [
        LayoutTable::kedmanee(),
        LayoutTable::pattachote(),
        LayoutTable::manoonchai(),
    ];
    let extra = if all_thai_layouts { &builtins[..] } else { &[] };
    let mut best: Option<(&str, String, LayoutTable)> = None;
    for layout in layouts.iter().chain(extra) {
        let mut start = before.len();
        let mut count = 0;
        for word in before.rsplit(' ') {
            if word.is_empty() || is_known_thai_compound(word) {
                break;
            }
            let Some((converted, Target::English)) = layout.convert(word) else {
                break;
            };
            if !converted.bytes().all(|b| b.is_ascii_alphabetic())
                || !is_known_english_fast(&converted)
            {
                break;
            }
            count += 1;
            start -= word.len();
            if start > 0 {
                start -= 1; // Keep the space that can share a grapheme with a leading Thai mark.
            }
        }
        let span = &context[start..];
        if count >= 2
            && best.as_ref().is_none_or(|(previous, _, _)| span.len() > previous.len())
        {
            let (replacement, _) = layout.convert(span)?;
            best = Some((span, replacement, layout.clone()));
        }
    }
    best
}

/// Smart manual conversion: uses primary layout(s), and in Auto mode also recognizes known words
/// typed on Kedmanee, Pattachote, or Manoonchai even if only one layout is installed locally!
pub fn convert_manual_smart(
    text: &str,
    primary_layouts: &[LayoutTable],
    auto_detect_all_thai: bool,
) -> Option<(String, Target, LayoutTable)> {
    let score_candidate = |conv: &str, tgt: Target| -> i32 {
        let words: Vec<&str> = conv.split_whitespace().collect();
        if words.is_empty() {
            return 0;
        }
        let known_count = words
            .iter()
            .filter(|w| match tgt {
                Target::Thai => is_known_thai_compound(w),
                Target::English => is_known_english_fast(w),
            })
            .count();
        if known_count == words.len() {
            100
        } else if known_count > 0 {
            75
        } else if tgt == Target::Thai && words.iter().all(|w| is_valid_thai_orthography(w, true)) {
            30
        } else {
            10
        }
    };

    let mut best: Option<(String, Target, LayoutTable, i32)> = None;
    for (idx, layout) in primary_layouts.iter().enumerate() {
        if let Some((conv, tgt)) = layout.convert(text) {
            let s = score_candidate(&conv, tgt) + if idx == 0 { 15 } else { 0 };
            if best.as_ref().is_none_or(|b| s > b.3) {
                best = Some((conv, tgt, layout.clone(), s));
            }
        }
    }

    if auto_detect_all_thai && best.as_ref().is_none_or(|b| b.3 < 90) {
        for builtin in [
            LayoutTable::kedmanee(),
            LayoutTable::pattachote(),
            LayoutTable::manoonchai(),
        ] {
            if let Some((conv, tgt)) = builtin.convert(text) {
                let s = score_candidate(&conv, tgt);
                if s >= 100 && best.as_ref().is_none_or(|b| s > b.3) {
                    best = Some((conv, tgt, builtin, s));
                }
            }
        }
    }

    if let Some((conv, tgt, layout, _)) = best {
        return Some((conv, tgt, layout));
    }
    let fallback = primary_layouts
        .first()
        .cloned()
        .unwrap_or_else(LayoutTable::kedmanee);
    fallback.convert(text).map(|(c, t)| (c, t, fallback))
}

#[cfg(test)]
pub fn detect_boundary_fast(text: &str) -> Option<(String, Target)> {
    detect_boundary_for_layout(text, &LayoutTable::kedmanee()).map(|(r, t, _)| (r, t))
}

#[cfg(test)]
pub fn detect_live_fast(word: &str) -> Option<(String, Target)> {
    detect_live_for_layout(word, &LayoutTable::kedmanee()).map(|(r, t, _)| (r, t))
}

pub struct Detector {
    thai: Option<ISpellChecker>,
    english: Option<ISpellChecker>,
}

impl Detector {
    #[cfg(test)]
    pub unsafe fn replacement(&self, text: &str, automatic: bool) -> Option<(String, Target)> {
        self.replacement_with_layouts(text, automatic, &[LayoutTable::kedmanee()])
            .map(|(r, t, _)| (r, t))
    }

    pub unsafe fn replacement_with_layouts(
        &self,
        text: &str,
        automatic: bool,
        layouts: &[LayoutTable],
    ) -> Option<(String, Target, LayoutTable)> {
        if !automatic {
            return convert_manual_smart(text, layouts, true);
        }
        if let Some((repl, target, matched)) = detect_boundary_multi(text, layouts) {
            if target == Target::Thai {
                let core = text.trim();
                if core.chars().all(|c| c.is_ascii_alphabetic())
                    && self.spellcheck_known(core, Target::English) == Some(true)
                {
                    return None;
                }
            }
            return Some((repl, target, matched.clone()));
        }
        for layout in layouts {
            let Some(result) = layout.convert(text) else {
                continue;
            };
            let source = if result.1 == Target::Thai {
                Target::English
            } else {
                Target::Thai
            };
            let raw_trimmed = text.trim();
            let conv_trimmed = result.0.trim();
            if source == Target::English && looks_like_code_or_url(raw_trimmed) {
                continue;
            }
            if self.known(raw_trimmed, source) == Some(false)
                && self.known(conv_trimmed, result.1) == Some(true)
            {
                return Some((result.0, result.1, layout.clone()));
            }
        }
        None
    }

    pub unsafe fn new() -> Self {
        let factory: Option<ISpellCheckerFactory> =
            CoCreateInstance(&SpellCheckerFactory, None, CLSCTX_INPROC_SERVER).ok();
        Self {
            thai: factory
                .as_ref()
                .and_then(|f| f.CreateSpellChecker(w!("th-TH")).ok()),
            english: factory
                .as_ref()
                .and_then(|f| f.CreateSpellChecker(w!("en-US")).ok()),
        }
    }

    unsafe fn spellcheck_known(&self, word: &str, language: Target) -> Option<bool> {
        let checker = match language {
            Target::Thai => &self.thai,
            Target::English => &self.english,
        }
        .as_ref()?;
        let wide: Vec<u16> = word.encode_utf16().chain(Some(0)).collect();
        let errors = checker.Check(PCWSTR(wide.as_ptr())).ok()?;
        let mut error = None;
        errors.Next(&mut error).ok().ok()?;
        Some(error.is_none())
    }

    unsafe fn known(&self, word: &str, language: Target) -> Option<bool> {
        let Some(word) = lexical(word, language) else {
            return Some(false);
        };
        match language {
            Target::Thai => {
                if is_known_thai_compound(word) {
                    return Some(true);
                }
            }
            Target::English => {
                if is_known_english_fast(word) {
                    return Some(true);
                }
            }
        }
        self.spellcheck_known(word, language)
    }

    pub unsafe fn suspicious_with_layouts(
        &self,
        word: &str,
        layouts: &[LayoutTable],
    ) -> Option<(String, Target, bool)> {
        if let Some((repl, tgt, _)) = detect_boundary_multi(word, layouts)
            .or_else(|| detect_live_multi(word.trim(), layouts))
        {
            return Some((repl, tgt, true));
        }
        for layout in layouts {
            if let Some((replacement, target)) = layout.convert(word) {
                if suspicious(word, &replacement, target, |w, lang| self.known(w, lang)) {
                    return Some((replacement, target, true));
                }
            }
        }
        let first = layouts.first()?;
        let (replacement, target) = first.convert(word)?;
        Some((replacement, target, false))
    }
}

fn suspicious(
    word: &str,
    replacement: &str,
    target: Target,
    known: impl Fn(&str, Target) -> Option<bool>,
) -> bool {
    let source = match target {
        Target::Thai => Target::English,
        Target::English => Target::Thai,
    };
    known(word, source) != Some(true) && known(replacement, target) == Some(true)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::convert::convert;

    #[test]
    fn manual_phrase_preserves_known_thai_and_spaces() {
        let layouts = [LayoutTable::kedmanee()];
        let (span, replacement, _) =
            manual_english_phrase("สวัสดี ทั ืฟทำ รห ", &layouts, false).unwrap();
        assert_eq!(span, " ทั ืฟทำ รห ");
        assert_eq!(replacement, " my name is ");
        assert!(manual_english_phrase("Hello รห", &layouts, false).is_none());
    }

    #[test]
    fn manual_is_not_dictionary_gated_and_auto_keeps_the_delimiter() {
        let detector = Detector {
            thai: None,
            english: None,
        };
        unsafe {
            assert!(detector.replacement("hello", false).is_some());
            assert!(detector.replacement("unknownname", false).is_some());
            assert!(detector.replacement("hello ", true).is_none());
            assert_eq!(
                detector.replacement("c]h; ", true),
                Some(("แล้ว ".into(), Target::Thai))
            );
            assert!(detector.replacement("dki ", true).is_none());
            assert_eq!(
                detector
                    .replacement(&"a".repeat(512), false)
                    .unwrap()
                    .0
                    .chars()
                    .count(),
                512
            );
        }
    }

    #[test]
    fn boundary_and_live_detect_pimtook_examples_and_thai_sentences() {
        // PimTook screenshot examples
        assert_eq!(
            detect_live_fast("mflv["),
            Some(("ทดสอบ".into(), Target::Thai))
        );
        assert_eq!(
            detect_live_fast("ะำหะ"),
            Some(("test".into(), Target::English))
        );
        assert_eq!(
            detect_live_fast("l;ylfu"),
            Some(("สวัสดี".into(), Target::Thai))
        );
        assert_eq!(
            detect_live_fast("็ำสสน"),
            Some(("Hello".into(), Target::English))
        );
        assert_eq!(
            detect_live_fast("้ำสสน"),
            Some(("hello".into(), Target::English))
        );
        // Unspaced Thai compounds and sentences
        assert_eq!(
            detect_live_fast("l;ylfu8iy["),
            Some(("สวัสดีครับ".into(), Target::Thai))
        );
        assert_eq!(
            detect_boundary_fast("ไนพสก "),
            Some(("world ".into(), Target::English))
        );
        assert_eq!(
            detect_boundary_fast("ไรืกนไห "),
            Some(("windows ".into(), Target::English))
        );
        assert_eq!(
            detect_boundary_fast("wfh "),
            Some(("ได้ ".into(), Target::Thai))
        );
        assert_eq!(
            detect_boundary_fast("8iy[ "),
            Some(("ครับ ".into(), Target::Thai))
        );
    }

    #[test]
    fn ambiguous_collisions_code_and_urls_never_false_trigger() {
        for safe in [
            "me ",
            "ทำ ",
            "ok ",
            "นา ",
            "id ",
            "รก ",
            "go; ",
            "do; ",
            "return; ",
            "https://google.com ",
            "www.test.co.th ",
            "user@example.com ",
            "snake_case ",
            "--help ",
            "-rf ",
            "file.exe ",
            "script.py ",
            "asdf ",
            "http ",
            "json ",
            "rust ",
            "thaiflip ",
            "chatchai ",
        ] {
            assert_eq!(detect_boundary_fast(safe), None, "boundary: {safe}");
            assert_eq!(detect_live_fast(safe.trim()), None, "live: {safe}");
        }
    }

    fn basic(word: &str, language: Target) -> Option<bool> {
        let Some(word) = lexical(word, language) else {
            return Some(false);
        };
        match language {
            Target::Thai => is_known_thai_compound(word).then_some(true),
            Target::English => is_known_english_fast(word).then_some(true),
        }
    }

    #[test]
    fn warns_for_known_corrections_without_flagging_normal_words() {
        for (word, expected) in [
            ("c]h;", true),
            ("้ำสสน", true),
            ("hello", false),
            ("แล้ว", false),
            ("unknownname", false),
        ] {
            let (replacement, target) = convert(word).unwrap();
            assert_eq!(
                suspicious(word, &replacement, target, basic),
                expected,
                "{word}"
            );
        }
    }

    #[test]
    fn dictionary_failure_does_not_claim_a_typo() {
        assert!(!suspicious("something", "ทดสอบ", Target::Thai, |_, _| None));
        assert_eq!(lexical("c]h;", Target::English), None);
        assert_eq!(lexical("้ำสสน", Target::Thai), None);
        assert_eq!(lexical("hello!", Target::English), Some("hello"));
    }

    #[test]
    fn multi_layout_auto_detects_kedmanee_pattachote_and_manoonchai() {
        let mut ked = LayoutTable::kedmanee();
        ked.hkl = 101;
        let mut pat = LayoutTable::pattachote();
        pat.hkl = 102;
        let mut man = LayoutTable::manoonchai();
        man.hkl = 103;
        let all = [ked.clone(), pat.clone(), man.clone()];

        // Live mid-typing picks the exact Thai layout that produces a real Thai/English word!
        let (r1, t1, l1) = detect_live_multi("l;ylfu", &all).unwrap();
        assert_eq!((r1.as_str(), t1, l1.hkl), ("สวัสดี", Target::Thai, 101));

        let (r2, t2, l2) = detect_live_multi("mogmuh", &all).unwrap();
        assert_eq!((r2.as_str(), t2, l2.hkl), ("สวัสดี", Target::Thai, 102));

        let (r3, t3, l3) = detect_live_multi("t;ut,m", &all).unwrap();
        assert_eq!((r3.as_str(), t3, l3.hkl), ("สวัสดี", Target::Thai, 103));

        // TH -> EN on Pattachote & Manoonchai
        let (r4, t4, l4) = detect_live_multi("ียเเว", std::slice::from_ref(&pat)).unwrap();
        assert_eq!((r4.as_str(), t4, l4.hkl), ("hello", Target::English, 102));

        let (r5, t5, l5) = detect_live_multi("อห้้ิ", std::slice::from_ref(&man)).unwrap();
        assert_eq!((r5.as_str(), t5, l5.hkl), ("hello", Target::English, 103));

        // Cross-layout smart manual conversion even when only Kedmanee is installed!
        let (m1, mt1, ml1) = convert_manual_smart("t;ut,m", &[ked.clone()], true).unwrap();
        assert_eq!((m1.as_str(), mt1, ml1.name), ("สวัสดี", Target::Thai, "มนูญชัย (Manoonchai)"));

        let (m2, mt2, ml2) = convert_manual_smart("ียเเว", &[ked], true).unwrap();
        assert_eq!((m2.as_str(), mt2, ml2.name), ("hello", Target::English, "ปัตตะโชติ (Pattachote)"));
    }
}
