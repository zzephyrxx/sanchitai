use chrono::{Datelike, NaiveDate};
use serde_json::{json, Value};

const SEED_DATA_JSON: &str = include_str!("../../../src/db/seed/seed-data.json");

pub const DEV_STAGE_ORDER: [&str; 5] = ["申请人", "入党积极分子", "发展对象", "预备党员", "正式党员"];

pub struct DevNodeSpec {
    pub no: &'static str,
    pub stage: &'static str,
    pub node: &'static str,
    pub materials: &'static [&'static str],
    pub req: &'static str,
    pub deadline: &'static str,
}

pub const DEV_NODES: &[DevNodeSpec] = &[
    DevNodeSpec {
        no: "1",
        stage: "申请人",
        node: "递交入党申请书",
        materials: &["入党申请书（本人手写）"],
        req: "本人自愿递交；一般应亲自书写",
        deadline: "",
    },
    DevNodeSpec {
        no: "2",
        stage: "申请人",
        node: "党组织派人谈话",
        materials: &["入党申请谈话通知书", "入党申请人谈话记录"],
        req: "收到申请书后1个月内派人谈话",
        deadline: "收到申请书后 1 个月内",
    },
    DevNodeSpec {
        no: "3",
        stage: "入党积极分子",
        node: "推荐并确定入党积极分子",
        materials: &["党员推荐/群团组织推优材料", "支委会（或支部大会）记录"],
        req: "采取党员推荐、群团组织推优等方式产生人选",
        deadline: "",
    },
    DevNodeSpec {
        no: "4",
        stage: "入党积极分子",
        node: "上级党委备案",
        materials: &["积极分子备案表", "本人简历及家庭主要成员情况"],
        req: "确定后及时报上级党委备案",
        deadline: "",
    },
    DevNodeSpec {
        no: "5",
        stage: "入党积极分子",
        node: "指定培养联系人",
        materials: &["培养联系人指定记录（1-2 名正式党员）"],
        req: "指定1-2名正式党员作培养联系人",
        deadline: "",
    },
    DevNodeSpec {
        no: "6",
        stage: "入党积极分子",
        node: "培养教育考察",
        materials: &[
            "入党积极分子考察登记表（每半年一次）",
            "思想汇报（每季度）",
            "校级党课结业证书",
        ],
        req: "考察期1年以上，每半年考察一次；每季度交思想汇报",
        deadline: "考察期 1 年以上",
    },
    DevNodeSpec {
        no: "7",
        stage: "发展对象",
        node: "确定发展对象",
        materials: &["征求意见记录", "确定为发展对象公示", "支委会讨论记录"],
        req: "经过1年以上培养考察，听取意见并公示后由支委会确定",
        deadline: "",
    },
    DevNodeSpec {
        no: "8",
        stage: "发展对象",
        node: "报上级党委备案",
        materials: &["发展对象备案报告", "确定为发展对象批复"],
        req: "报上级党委备案，未备案不得发展",
        deadline: "",
    },
    DevNodeSpec {
        no: "9",
        stage: "发展对象",
        node: "确定入党介绍人",
        materials: &["入党介绍人指定记录（2 名正式党员）"],
        req: "确定2名正式党员作入党介绍人",
        deadline: "",
    },
    DevNodeSpec {
        no: "10",
        stage: "发展对象",
        node: "政治审查",
        materials: &["综合性政审报告", "函调/外调材料", "个人自传", "与本人谈话记录"],
        req: "必须严格政治审查，未政审或政审不合格不得发展",
        deadline: "未政审或政审不合格不得发展",
    },
    DevNodeSpec {
        no: "11",
        stage: "发展对象",
        node: "短期集中培训",
        materials: &["培训通知/名单/考勤", "结业证书"],
        req: "集中培训不少于3天（或24学时）",
        deadline: "不少于 3 天（或 24 学时）",
    },
    DevNodeSpec {
        no: "12",
        stage: "发展对象",
        node: "发展对象考核四件套",
        materials: &["集中考试", "志愿时长核验", "谈心谈话", "个人答辩"],
        req: "考试+志愿时长+谈话+答辩四件套",
        deadline: "",
    },
    DevNodeSpec {
        no: "13",
        stage: "发展对象",
        node: "支委会拟接收审查+党委预审",
        materials: &["支委会拟接收预备党员审查会议记录", "党委预审批复"],
        req: "支委会审查后报上级党委预审",
        deadline: "",
    },
    DevNodeSpec {
        no: "14",
        stage: "发展对象",
        node: "领取并填写《入党志愿书》",
        materials: &["入党志愿书（钢笔/毛笔，不得涂改）"],
        req: "在介绍人指导下用钢笔/毛笔填写，不得涂改",
        deadline: "",
    },
    DevNodeSpec {
        no: "15",
        stage: "预备党员",
        node: "支部大会讨论接收表决",
        materials: &["支部大会会议记录", "表决票决结果", "志愿书决议页"],
        req: "到会有表决权人数超过应到会人数半数方可开会",
        deadline: "到会有表决权人数须超过应到会半数",
    },
    DevNodeSpec {
        no: "16",
        stage: "预备党员",
        node: "上级党委派人谈话",
        materials: &["谈话人意见（填入志愿书）"],
        req: "党委派人同本人谈话",
        deadline: "",
    },
    DevNodeSpec {
        no: "17",
        stage: "预备党员",
        node: "上级党委审批",
        materials: &["党委审批意见", "接收预备党员批复"],
        req: "党委集体审议、逐个表决，3个月内审批",
        deadline: "党委 3 个月内审批",
    },
    DevNodeSpec {
        no: "18",
        stage: "预备党员",
        node: "宣布与材料报送",
        materials: &["宣布记录", "审批请示与备案材料"],
        req: "及时宣布并组织宣誓",
        deadline: "",
    },
    DevNodeSpec {
        no: "19",
        stage: "预备党员",
        node: "编入党小组/告知党费规定",
        materials: &["支部安排记录"],
        req: "编入党支部（党小组）参加组织生活",
        deadline: "",
    },
    DevNodeSpec {
        no: "20",
        stage: "预备党员",
        node: "入党宣誓",
        materials: &["宣誓仪式记录/照片"],
        req: "一般及时举行入党宣誓仪式",
        deadline: "",
    },
    DevNodeSpec {
        no: "21",
        stage: "预备党员",
        node: "预备期教育考察",
        materials: &["预备党员考察表", "预备期思想汇报（每季度）"],
        req: "预备期1年，每季度书面汇报；每半年考察一次",
        deadline: "预备期 1 年（自支部大会通过之日算）",
    },
    DevNodeSpec {
        no: "22",
        stage: "预备党员",
        node: "转正申请与公示审查",
        materials: &["转正申请书（预备期满前一周递交）", "支部考察报告", "公示记录"],
        req: "预备期满前一周本人书面提出转正申请",
        deadline: "预备期满前本人书面提出",
    },
    DevNodeSpec {
        no: "23",
        stage: "预备党员",
        node: "支部大会讨论转正表决",
        materials: &["支部大会会议记录", "票决结果", "公示情况"],
        req: "支部大会讨论表决，程序同接收大会",
        deadline: "",
    },
    DevNodeSpec {
        no: "24",
        stage: "预备党员",
        node: "转正前征求意见",
        materials: &["征求党内外群众意见谈话记录"],
        req: "征求党内外群众意见并形成谈话记录",
        deadline: "转正大会前",
    },
    DevNodeSpec {
        no: "25",
        stage: "正式党员",
        node: "材料归档",
        materials: &[
            "入党志愿书",
            "入党申请书",
            "政审材料",
            "转正申请书",
            "培养教育考察材料",
        ],
        req: "全部发展材料归档，存入本人人事档案",
        deadline: "转正后存入人事档案",
    },
];

pub fn dev_nodes_json() -> Value {
    Value::Array(
        DEV_NODES
            .iter()
            .map(|n| {
                json!({
                    "no": n.no,
                    "stage": n.stage,
                    "node": n.node,
                    "materials": n.materials,
                    "req": n.req,
                    "deadline": n.deadline
                })
            })
            .collect(),
    )
}

pub fn normalize_material_name(name: &str) -> String {
    let mut out = String::new();
    let mut depth = 0usize;
    for ch in name.chars() {
        if ch == '（' || ch == '(' {
            depth += 1;
            continue;
        }
        if ch == '）' || ch == ')' {
            depth = depth.saturating_sub(1);
            continue;
        }
        if depth > 0 {
            continue;
        }
        if ch == '《' || ch == '》' || ch.is_whitespace() {
            continue;
        }
        out.push(ch);
    }
    out
}

pub fn find_matched_material<'a>(
    materials: &'a [Value],
    node_no: &str,
    expected_name: &str,
) -> Option<&'a Value> {
    let target_norm = normalize_material_name(expected_name);
    let exact_key = format!("{node_no}-{expected_name}");

    if let Some(hit) = materials.iter().find(|m| {
        let no = m.get("no").and_then(|v| v.as_str()).unwrap_or("");
        let name = m.get("name").and_then(|v| v.as_str()).unwrap_or("");
        format!("{no}-{name}") == exact_key || (no == node_no && normalize_material_name(name) == target_norm)
    }) {
        return Some(hit);
    }

    if let Some(hit) = materials.iter().find(|m| {
        let name = m.get("name").and_then(|v| v.as_str()).unwrap_or("");
        let mn = normalize_material_name(name);
        !mn.is_empty() && !target_norm.is_empty() && (mn == target_norm || mn.contains(&target_norm) || target_norm.contains(&mn))
    }) {
        return Some(hit);
    }

    let prefix: String = target_norm.chars().take(5).collect();
    if prefix.chars().count() >= 3 {
        return materials.iter().find(|m| {
            let name = m.get("name").and_then(|v| v.as_str()).unwrap_or("");
            normalize_material_name(name).contains(&prefix)
        });
    }
    None
}

pub fn compute_next_dev_node(stage: &str, materials: &[Value]) -> String {
    for node in DEV_NODES.iter().filter(|n| n.stage == stage) {
        let all_archived = !node.materials.is_empty()
            && node.materials.iter().all(|mat_name| {
                find_matched_material(materials, node.no, mat_name)
                    .and_then(|m| m.get("status"))
                    .and_then(|v| v.as_str())
                    == Some("已归档")
            });
        if !all_archived {
            return node.node.to_string();
        }
    }
    String::new()
}

pub fn builtin_doc_templates() -> Vec<Value> {
    serde_json::from_str::<Value>(SEED_DATA_JSON)
        .ok()
        .and_then(|v| v.get("docTemplates").and_then(|t| t.as_array()).cloned())
        .unwrap_or_default()
}

pub fn builtin_policy_cards() -> Vec<Value> {
    vec![
        json!({
            "id": "p01",
            "title": "“三会一课”与主题党日频次口径",
            "category": "组织生活",
            "docNo": "2018年11月中共中央印发",
            "source": "《中国共产党支部工作条例（试行）》第十一至十六条",
            "url": "https://www.12371.cn/2018/11/25/ARTI1543146320637564.shtml",
            "tags": ["三会一课", "主题党日"],
            "points": [
                "支部党员大会：一般每季度召开 1 次；表决事项以赞成票超过应到会有表决权党员半数为通过",
                "支部委员会会议：一般每月召开 1 次（须半数以上委员到会方可进行）",
                "党小组会：一般每月召开 1 次，组织党员参加政治学习、谈心谈话、开展批评和自我批评",
                "党课：一般每季度至少 1 次；主题党日：每月相对固定 1 天开展（学习、组织生活、民主议事、志愿服务）"
            ]
        }),
        json!({
            "id": "p02",
            "title": "发展党员工作五阶段 25 步硬时限",
            "category": "发展党员",
            "docNo": "中办发〔2014〕33号",
            "source": "《中国共产党发展党员工作细则》全章节核心时限",
            "url": "https://www.12371.cn/special/fzdylc/",
            "tags": ["发展党员", "25步流程"],
            "points": [
                "入党申请谈话：党组织收到入党申请书后，应当在 1 个月内派人同入党申请人谈话",
                "入党积极分子考察期：1 年以上（自党支部确定为积极分子之日起算），每半年考察 1 次",
                "发展对象短期集中培训：不少于 3 天（或不少于 24 学时），未经培训（除个别特殊情况外）不能发展",
                "预备期与党委审批：预备期为 1 年（自支部大会通过之日起算）；上级党委对支部上报的接收决议须在 3 个月内审批"
            ]
        }),
        json!({
            "id": "p03",
            "title": "党费收缴、使用和管理规定",
            "category": "党费与党务公开",
            "docNo": "中组发〔2008〕3号",
            "source": "《关于中国共产党党费收缴、使用和管理的规定》",
            "url": "https://news.12371.cn/2015/10/28/ARTI1446023667889287.shtml",
            "tags": ["党费"],
            "points": [
                "学生党员：每月交纳党费 0.2 元",
                "有工资收入的党员按税后月收入分档：≤3000 元交 0.5%；3000-5000 元交 1%；5000-10000 元交 1.5%；>10000 元交 2%",
                "交纳要求：党员应当主动按月交纳党费；无正当理由连续 6 个月不交纳党费的，按自行脱党处理",
                "减免程序：交纳党费确有困难的党员，经党支部研究，报上一级党委批准后，可以少交或免交"
            ]
        }),
        json!({
            "id": "p04",
            "title": "组织生活会与民主评议党员制度",
            "category": "组织生活",
            "docNo": "《支部工作条例》第十七、十八条",
            "source": "《中国共产党支部工作条例（试行）》第五章",
            "url": "https://www.12371.cn/2018/11/25/ARTI1543146320637564.shtml",
            "tags": ["组织生活", "民主评议"],
            "points": [
                "组织生活会：党支部每年至少召开 1 次，一般安排在第四季度，也可以根据工作需要随时召开",
                "民主评议党员：一般每年开展 1 次，按照个人自评、党员互评、民主测评的程序，可结合组织生活会一并进行",
                "评议等次：分为优秀、合格、基本合格、不合格（其中优秀档次党员比例一般不超过党员总数的 1/3）"
            ]
        }),
        json!({
            "id": "p05",
            "title": "谈心谈话制度与支部委员会设置",
            "category": "支部建设",
            "docNo": "《支部工作条例》第十九至二十三条",
            "source": "《中国共产党支部工作条例（试行）》第五、六章",
            "url": "https://www.12371.cn/2018/11/25/ARTI1543146320637564.shtml",
            "tags": ["谈心谈话", "组织建设"],
            "points": [
                "谈心谈话频次：党支部委员之间、党支部委员和党员之间、党员和党员之间，每年谈心谈话一般不少于 1 次",
                "委员会设置：正式党员 7 人以上的党支部设立支部委员会（委员 3 至 5 人，最多不超过 7 人）；不足 7 人的设书记 1 名",
                "任期与述职：高校等基层党支部委员会每届任期一般 3 年；党支部书记每年应当向上级党组织和党支部党员大会述职"
            ]
        }),
        json!({
            "id": "p06",
            "title": "党员教育管理与党籍/组织关系规范",
            "category": "党员教育管理",
            "docNo": "2019年5月中共中央印发",
            "source": "《中国共产党党员教育管理工作条例》",
            "url": "https://www.12371.cn/2019/05/21/ARTI1558449177626771.shtml",
            "tags": ["党员教育", "组织关系"],
            "points": [
                "集中学习学时：党支部每年组织党员集中学习不少于 32 学时；党支部书记和班子成员每年集中学习不少于 56 学时",
                "组织关系转接：外出学习、工作、生活 6 个月以上且地点相对固定的，应当转移正式组织关系；6 个月以内的开具党员证明信",
                "流动党员管理：外出流动党员应当至少每半年向流出地党组织汇报 1 次外出期间思想、学习和工作情况",
                "高校毕业生党员：已经落实工作单位的，将组织关系及时转移到单位党组织；尚未落实的，可转移到本人或父母居住地街道社区党组织"
            ]
        }),
        json!({
            "id": "p07",
            "title": "基层党组织换届选举工作规范",
            "category": "支部建设",
            "docNo": "2020年7月中共中央印发",
            "source": "《中国共产党基层组织选举工作条例》",
            "url": "https://www.12371.cn/2020/07/20/ARTI1595242491980252.shtml",
            "tags": ["换届选举", "组织建设"],
            "points": [
                "有效到会人数：进行选举时，有选举权的到会人数不少于应到会人数的五分之四（≥ 4/5），会议有效",
                "差额选举比例：委员候选人采用差额选举办法，候选人名额多于应选名额不少于 20%；书记、副书记一般由支委会等额选举产生",
                "投票与计票：收回选票数等于或少于发出选票数，选举有效；被选举人获得赞成票超过应到会有选举权人数半数，始得当选"
            ]
        }),
        json!({
            "id": "p08",
            "title": "普通高等学校学生党支部建设标准",
            "category": "支部建设",
            "docNo": "2021年4月修订",
            "source": "《中国共产党普通高等学校基层组织工作条例》",
            "url": "https://www.12371.cn/2021/04/22/ARTI1619087467469356.shtml",
            "tags": ["高校党建", "学生支部"],
            "points": [
                "支部设置方式：学生党支部可以按照年级、专业、学科方向、课题组、实验室或学生宿舍社区等灵活设置",
                "团组织推优：推荐优秀团员作为入党积极分子，是高校培养和发展学生党员的重要渠道（28 周岁以下团员入党一般应经团推优）",
                "先锋模范作用：引导学生党员在政治学习、学术科研、学风建设、志愿服务与社会实践中发挥模范带头作用"
            ]
        }),
        json!({
            "id": "p09",
            "title": "支部党务公开内容、程序与时限",
            "category": "党费与党务公开",
            "docNo": "2017年12月中共中央印发",
            "source": "《中国共产党党务公开条例（试行）》",
            "url": "https://news.12371.cn/2017/12/25/ARTI1514189328408335.shtml",
            "tags": ["党务公开"],
            "points": [
                "公开内容：支部决议部署执行情况、思想政治建设、“三会一课”与组织生活落实、发展党员公示、党费收缴情况等",
                "标准程序：按照“提出 — 审核 — 审批 — 实施”四步程序进行，一般先党内后党外，严守保密与个人信息脱敏纪律",
                "发展公示期：确定发展对象、接收预备党员、预备党员转正等环节公示期一般不少于 5 个工作日"
            ]
        }),
        json!({
            "id": "p10",
            "title": "党的六大纪律与支部日常纪检监督",
            "category": "纪律与处分",
            "docNo": "2023年12月修订（2024年1月施行）",
            "source": "《中国共产党纪律处分条例》全文",
            "url": "https://www.12371.cn/2023/12/27/ARTI1703689211048182.shtml",
            "tags": ["纪律教育", "六大纪律"],
            "points": [
                "六大纪律体系：政治纪律、组织纪律、廉洁纪律、群众纪律、工作纪律、生活纪律（政治纪律是最重要、最根本、最关键的纪律）",
                "组织纪律红线：违反民主集中制原则、不按规定请示报告重大事项、在发展党员工作中违反程序和规定的，依规予以处分",
                "支部纪检职责：把纪律学习作为必修课，抓早抓小、防微杜渐，结合“三会一课”与主题党日开展常态化警示教育"
            ]
        }),
    ]
}

pub fn default_monthly_tasks() -> Vec<Value> {
    vec![
        json!({
            "id": "mt-committee",
            "title": "支部委员会",
            "category": "组织生活",
            "kind": "支委会",
            "cadence": "monthly",
            "targetCount": 1,
            "defaultStart": "14:00",
            "defaultEnd": "16:00",
            "defaultAgenda": ["审议本月支部工作安排", "上月重点任务销号与分工"],
            "note": "一般每月召开 1 次，须半数以上委员到会",
            "builtin": true,
            "enabled": true
        }),
        json!({
            "id": "mt-party-day",
            "title": "主题党日活动",
            "category": "组织生活",
            "kind": "主题党日",
            "cadence": "monthly",
            "targetCount": 1,
            "defaultStart": "14:00",
            "defaultEnd": "15:30",
            "defaultAgenda": ["专题政治理论学习", "主题研讨或志愿实践"],
            "note": "每月相对固定 1 天开展",
            "builtin": true,
            "enabled": true
        }),
        json!({
            "id": "mt-party-group",
            "title": "党小组会",
            "category": "组织生活",
            "kind": "党小组会",
            "cadence": "monthly",
            "targetCount": 1,
            "defaultStart": "15:00",
            "defaultEnd": "16:30",
            "defaultAgenda": ["政治学习与思想汇报交流", "落实支部近期工作任务"],
            "note": "一般每月 1 次，按党小组分别开展",
            "builtin": true,
            "enabled": true
        }),
        json!({
            "id": "mt-fee-check",
            "title": "月度党费收缴核对",
            "category": "党务常规",
            "kind": "日常事务",
            "cadence": "monthly",
            "targetCount": 1,
            "defaultStart": "09:00",
            "defaultEnd": "10:30",
            "defaultAgenda": ["核对本月党员党费收缴台账", "登记已缴并提醒未缴成员"],
            "note": "按月收缴党费并及时上缴学院党委",
            "builtin": true,
            "enabled": true
        }),
        json!({
            "id": "mt-assembly",
            "title": "支部党员大会",
            "category": "组织生活",
            "kind": "党员大会",
            "cadence": "quarterly",
            "targetCount": 1,
            "defaultStart": "16:00",
            "defaultEnd": "18:00",
            "defaultAgenda": ["传达上级党组织重要精神", "讨论表决支部重大事项"],
            "note": "一般每季度召开 1 次",
            "builtin": true,
            "enabled": true
        }),
        json!({
            "id": "mt-lesson",
            "title": "专题党课",
            "category": "理论学习",
            "kind": "党课",
            "cadence": "quarterly",
            "targetCount": 1,
            "defaultStart": "16:30",
            "defaultEnd": "17:30",
            "defaultAgenda": ["支部书记/支委讲授专题党课", "学习体会交流研讨"],
            "note": "一般每季度至少 1 次（可并入党员大会）",
            "builtin": true,
            "enabled": true
        }),
        json!({
            "id": "mt-talks",
            "title": "谈心谈话推进",
            "category": "党务常规",
            "kind": "日常事务",
            "cadence": "monthly",
            "targetCount": 1,
            "defaultStart": "14:00",
            "defaultEnd": "15:00",
            "defaultAgenda": ["与入党申请人/积极分子或党员开展谈心谈话", "同步记录至谈心谈话台账"],
            "note": "关注新递交入党申请书 1 个月内必谈要求",
            "builtin": true,
            "enabled": true
        }),
    ]
}

pub fn default_point_rules() -> Vec<Value> {
    vec![
        json!({ "id": "base-study-absent", "category": "base", "sub_category": "base_politics_study", "label": "未按要求参加政治理论培训/主题教育/红色实践", "description": "未按要求参加 1 次扣 5 分", "default_score": -5, "calc_mode": "count", "unit_label": "次", "builtin": true, "enabled": true }),
        json!({ "id": "base-study-notes", "category": "base", "sub_category": "base_politics_study", "label": "未完成学习任务（学习笔记/心得体会）", "description": "未完成学习任务 1 次扣 8 分", "default_score": -8, "calc_mode": "count", "unit_label": "次", "builtin": true, "enabled": true }),
        json!({ "id": "base-study-fail", "category": "base", "sub_category": "base_politics_study", "label": "政治理论培训考核不合格", "description": "培训考核不合格扣 15 分", "default_score": -15, "calc_mode": "fixed", "builtin": true, "enabled": true }),
        json!({ "id": "base-task-refuse", "category": "base", "sub_category": "base_politics_task", "label": "无故拒绝党组织安排", "description": "无故拒绝组织安排扣 5 分", "default_score": -5, "calc_mode": "count", "unit_label": "次", "builtin": true, "enabled": true }),
        json!({ "id": "base-task-perfunctory", "category": "base", "sub_category": "base_politics_task", "label": "敷衍完成党组织交办任务", "description": "敷衍完成交办任务 1 次扣 3 分", "default_score": -3, "calc_mode": "count", "unit_label": "次", "builtin": true, "enabled": true }),
        json!({ "id": "base-meeting-absent", "category": "base", "sub_category": "base_discipline_meeting", "label": "缺席「三会一课」/ 主题党日", "description": "缺席 1 次扣 1 分（迟到早退累计 3 次按缺席 1 次处理）", "default_score": -1, "calc_mode": "count", "unit_label": "次", "builtin": true, "enabled": true }),
        json!({ "id": "base-meeting-life-absent", "category": "base", "sub_category": "base_discipline_meeting", "label": "缺席组织生活会 / 民主评议党员", "description": "缺席组织生活会或民主评议党员 1 次扣 5 分", "default_score": -5, "calc_mode": "count", "unit_label": "次", "builtin": true, "enabled": true }),
        json!({ "id": "base-meeting-late3", "category": "base", "sub_category": "base_discipline_meeting", "label": "迟到/早退累计满 3 次折算缺席", "description": "迟到早退累计 3 次按缺席 1 次扣 1 分", "default_score": -1, "calc_mode": "count", "unit_label": "次(每3次)", "builtin": true, "enabled": true }),
        json!({ "id": "base-fee-late", "category": "base", "sub_category": "base_discipline_fee", "label": "无故迟交党费", "description": "无故迟交党费 1 次扣 3 分", "default_score": -3, "calc_mode": "count", "unit_label": "次", "builtin": true, "enabled": true }),
        json!({ "id": "base-fee-unpaid", "category": "base", "sub_category": "base_discipline_fee", "label": "少交 / 不交党费", "description": "少交或不交党费 1 次扣 5 分", "default_score": -5, "calc_mode": "count", "unit_label": "次", "builtin": true, "enabled": true }),
        json!({ "id": "base-morality-speech", "category": "base", "sub_category": "base_morality", "label": "发表不当政治言论", "description": "发表不当政治言论 1 次扣 5 分", "default_score": -5, "calc_mode": "count", "unit_label": "次", "builtin": true, "enabled": true }),
        json!({ "id": "base-morality-image", "category": "base", "sub_category": "base_morality", "label": "故意损害党组织形象", "description": "故意损害党组织形象扣 10 分", "default_score": -10, "calc_mode": "fixed", "builtin": true, "enabled": true }),
        json!({ "id": "duty-study-gpa", "category": "duty", "sub_category": "duty_study", "label": "学业成绩达标（本科加权≥75 / 研≥80）", "description": "上学期加权平均分达到标准加 5 分", "default_score": 5, "calc_mode": "fixed", "builtin": true, "enabled": true }),
        json!({ "id": "duty-study-lecture", "category": "duty", "sub_category": "duty_study", "label": "参加学术讲座与专题报告", "description": "0.5 分/次", "default_score": 0.5, "calc_mode": "count", "unit_label": "次", "builtin": true, "enabled": true }),
        json!({ "id": "duty-study-comp-school", "category": "duty", "sub_category": "duty_study", "label": "参加校级及以上学科竞赛", "description": "参加校级及以上竞赛 1 分/次", "default_score": 1, "calc_mode": "count", "unit_label": "次", "builtin": true, "enabled": true }),
        json!({ "id": "duty-study-project", "category": "duty", "sub_category": "duty_study", "label": "科研/工程项目经历", "description": "参与科研/工程项目 2 分/项", "default_score": 2, "calc_mode": "count", "unit_label": "项", "builtin": true, "enabled": true }),
        json!({ "id": "duty-study-award-school", "category": "duty", "sub_category": "duty_study", "label": "竞赛获奖 · 校级奖", "description": "校级奖 +2 分（核心 100%，参与 50%）", "default_score": 2, "calc_mode": "role_half", "builtin": true, "enabled": true }),
        json!({ "id": "duty-study-award-province", "category": "duty", "sub_category": "duty_study", "label": "竞赛获奖 · 省级奖", "description": "省级奖 +6 分（核心 100%，参与 50%）", "default_score": 6, "calc_mode": "role_half", "builtin": true, "enabled": true }),
        json!({ "id": "duty-study-award-national", "category": "duty", "sub_category": "duty_study", "label": "竞赛获奖 · 国家级奖", "description": "国家级奖 +10 分（核心 100%，参与 50%）", "default_score": 10, "calc_mode": "role_half", "builtin": true, "enabled": true }),
        json!({ "id": "duty-study-research", "category": "duty", "sub_category": "duty_study", "label": "科研成果（论文/专利/软著等）", "description": "2 分/项（核心 100%，参与 50%）", "default_score": 2, "calc_mode": "role_half", "builtin": true, "enabled": true }),
        json!({ "id": "duty-practice-campus", "category": "duty", "sub_category": "duty_practice", "label": "参加文化建设、党建宣传等实践活动", "description": "0.5 分/次", "default_score": 0.5, "calc_mode": "count", "unit_label": "次", "builtin": true, "enabled": true }),
        json!({ "id": "duty-practice-summer", "category": "duty", "sub_category": "duty_practice", "label": "社会实践立项/红色研学团队", "description": "2 分/项", "default_score": 2, "calc_mode": "count", "unit_label": "项", "builtin": true, "enabled": true }),
        json!({ "id": "duty-volunteer-hours", "category": "duty", "sub_category": "duty_volunteer", "label": "志愿服务时长（每 20 小时记 1 分）", "description": "参与各类志愿服务，20 小时 = 1 分", "default_score": 1, "calc_mode": "hours_20", "unit_label": "小时", "builtin": true, "enabled": true }),
        json!({ "id": "duty-volunteer-help", "category": "duty", "sub_category": "duty_volunteer", "label": "结对帮扶与为群众办实事", "description": "完成结对帮扶并留痕记录记 5 分", "default_score": 5, "calc_mode": "fixed", "builtin": true, "enabled": true }),
        json!({ "id": "bonus-exemplar", "category": "bonus", "sub_category": "bonus", "label": "先进典型（重大突出表现/媒体报道）", "description": "上级党组织认定 +10 分", "default_score": 10, "calc_mode": "fixed", "builtin": true, "enabled": true }),
        json!({ "id": "bonus-branch-secretary", "category": "bonus", "sub_category": "bonus", "label": "基层党支部书记年度履职附加分", "description": "党支部书记年度履职尽责 +5 分", "default_score": 5, "calc_mode": "fixed", "builtin": true, "enabled": true }),
        json!({ "id": "bonus-branch-committee", "category": "bonus", "sub_category": "bonus", "label": "党支部委员年度履职附加分", "description": "支部委员年度履职尽责 +3 分", "default_score": 3, "calc_mode": "fixed", "builtin": true, "enabled": true }),
        json!({ "id": "penalty-discipline", "category": "penalty", "sub_category": "penalty", "label": "违反规章制度受通报批评", "description": "每次通报批评扣 10 分", "default_score": -10, "calc_mode": "count", "unit_label": "次", "builtin": true, "enabled": true }),
    ]
}

/// 与前端 work-data/index.ts::buildLegacyCommitteeSlots 保持一致的默认支委会 5 席位合成逻辑
pub fn default_committee_slots(payload: &Value) -> Vec<Value> {
    let active_members: Vec<&Value> = payload
        .get("members")
        .and_then(|v| v.as_array())
        .map(|arr| {
            arr.iter()
                .filter(|m| {
                    let st = m.get("lifecycle_status").and_then(|v| v.as_str()).unwrap_or("在册正常");
                    st != "已转出" && st != "已归档"
                })
                .collect()
        })
        .unwrap_or_default();

    let find_holder = |role_title: &str| -> Value {
        active_members
            .iter()
            .find(|m| m.get("role").and_then(|v| v.as_str()) == Some(role_title))
            .and_then(|m| m.get("id").and_then(|v| v.as_str()))
            .map(|id| Value::String(id.to_string()))
            .unwrap_or(Value::Null)
    };

    let mut slots = vec![
        json!({
            "id": "slot-secretary",
            "level": "secretary",
            "title": "书记",
            "duty": "主持支部全面工作 · 召集支委会和党员大会",
            "member_id": find_holder("书记")
        }),
        json!({
            "id": "slot-builtin-0",
            "level": "deputy",
            "title": "副书记",
            "duty": "协助书记日常工作 · 联系服务群众与制度建设",
            "member_id": find_holder("副书记")
        }),
        json!({
            "id": "slot-builtin-1",
            "level": "committee",
            "title": "组织委员",
            "duty": "发展党员工作 · 党费收缴与组织关系转接",
            "member_id": find_holder("组织委员")
        }),
        json!({
            "id": "slot-builtin-2",
            "level": "committee",
            "title": "宣传委员",
            "duty": "政治理论学习 · 宣传教育与思想文化工作",
            "member_id": find_holder("宣传委员")
        }),
        json!({
            "id": "slot-builtin-3",
            "level": "committee",
            "title": "纪检委员",
            "duty": "党风党纪教育 · 党内监督与党员民主权利保障",
            "member_id": find_holder("纪检委员")
        }),
    ];

    if let Some(youth) = payload.get("youth_committee_slots").and_then(|v| v.as_array()) {
        for y in youth {
            let id = y.get("id").and_then(|v| v.as_str()).unwrap_or("").trim();
            let title = y.get("title").and_then(|v| v.as_str()).unwrap_or("青年委员").trim();
            if id.is_empty() || slots.iter().any(|s| s.get("id").and_then(|v| v.as_str()) == Some(id)) {
                continue;
            }
            let duty = y
                .get("duty")
                .and_then(|v| v.as_str())
                .filter(|s| !s.trim().is_empty())
                .unwrap_or("联系青年团员 · 组织文体实践与推优入党");
            let mid = y
                .get("member_id")
                .and_then(|v| v.as_str())
                .map(|s| Value::String(s.to_string()))
                .unwrap_or(Value::Null);
            slots.push(json!({
                "id": id,
                "level": "committee",
                "title": if title.is_empty() { "青年委员" } else { title },
                "duty": duty,
                "member_id": mid
            }));
        }
    }
    slots
}

/// 读取当前生效支委席位（保留未持久化时的默认 5 席位，且保证书记席位存在）
pub fn effective_committee_slots(payload: &Value) -> Vec<Value> {
    if let Some(arr) = payload.get("committee_slots").and_then(|v| v.as_array()) {
        if !arr.is_empty() {
            let mut normalized: Vec<Value> = arr.clone();
            let has_sec = normalized
                .iter()
                .any(|s| s.get("level").and_then(|v| v.as_str()) == Some("secretary"));
            if !has_sec {
                let sec_holder = payload
                    .get("members")
                    .and_then(|v| v.as_array())
                    .and_then(|ms| {
                        ms.iter().find(|m| {
                            let st = m.get("lifecycle_status").and_then(|v| v.as_str()).unwrap_or("在册正常");
                            st != "已转出" && st != "已归档" && m.get("role").and_then(|v| v.as_str()) == Some("书记")
                        })
                    })
                    .and_then(|m| m.get("id").and_then(|v| v.as_str()))
                    .map(|s| Value::String(s.to_string()))
                    .unwrap_or(Value::Null);
                normalized.insert(
                    0,
                    json!({
                        "id": "slot-secretary",
                        "level": "secretary",
                        "title": "书记",
                        "duty": "主持支部全面工作 · 召集支委会和党员大会",
                        "member_id": sec_holder
                    }),
                );
            }
            return normalized;
        }
    }
    default_committee_slots(payload)
}

fn is_windows_reserved_name(name: &str) -> bool {
    let base = name.split('.').next().unwrap_or(name).to_ascii_uppercase();
    matches!(
        base.as_str(),
        "CON"
            | "PRN"
            | "AUX"
            | "NUL"
            | "COM1"
            | "COM2"
            | "COM3"
            | "COM4"
            | "COM5"
            | "COM6"
            | "COM7"
            | "COM8"
            | "COM9"
            | "LPT1"
            | "LPT2"
            | "LPT3"
            | "LPT4"
            | "LPT5"
            | "LPT6"
            | "LPT7"
            | "LPT8"
            | "LPT9"
    )
}

/// 档案柜模板路径解析（与 src/utils/archive-templates.ts 及 archive_fs.rs 保持一致）
pub fn sanitize_archive_segment(raw: &str) -> String {
    let mut cleaned = String::new();
    for ch in raw.chars() {
        if (ch as u32) < 32 {
            continue;
        }
        if matches!(ch, '/' | '\\' | ':' | '*' | '?' | '"' | '<' | '>' | '|') {
            cleaned.push('·');
        } else {
            cleaned.push(ch);
        }
    }
    let collapsed = cleaned.split_whitespace().collect::<Vec<_>>().join(" ");
    let trimmed = collapsed.trim().trim_end_matches(['.', ' ']).to_string();
    if trimmed.is_empty()
        || trimmed == "."
        || trimmed == ".."
        || trimmed.to_ascii_lowercase().starts_with(".sct-")
    {
        return String::new();
    }
    if is_windows_reserved_name(&trimmed) {
        return format!("_{trimmed}");
    }
    trimmed
}

/// 严格校验 YYYY-MM 格式，杜绝 UTF-8 切片与非法月份 panic
pub fn parse_year_month(raw: &str) -> Result<(i32, u32, String), String> {
    let s = raw.trim();
    let b = s.as_bytes();
    if b.len() != 7 || b[4] != b'-' || !b[0..4].iter().all(u8::is_ascii_digit) || !b[5..7].iter().all(u8::is_ascii_digit) {
        return Err(format!("无效的月份格式「{s}」，必须为 YYYY-MM（如 2026-12）"));
    }
    let year: i32 = s[0..4].parse().map_err(|_| format!("无效年份：{s}"))?;
    let month: u32 = s[5..7].parse().map_err(|_| format!("无效月份：{s}"))?;
    if !(1900..=2100).contains(&year) || !(1..=12).contains(&month) {
        return Err(format!("月份超出有效范围：{s}"));
    }
    Ok((year, month, format!("{year:04}-{month:02}")))
}

/// 严格校验 YYYY-MM-DD 格式
pub fn parse_iso_date(raw: &str) -> Result<NaiveDate, String> {
    let s = raw.trim();
    let b = s.as_bytes();
    if b.len() != 10 || b[4] != b'-' || b[7] != b'-' {
        return Err(format!("无效日期格式「{s}」，必须为 YYYY-MM-DD"));
    }
    NaiveDate::parse_from_str(s, "%Y-%m-%d").map_err(|_| format!("无效日历日期：{s}"))
}

/// 安全 RFC 4180 CSV 单元格转义 + Excel/WPS 公式注入防御
pub fn escape_csv_cell(raw: &str) -> String {
    let trimmed_start = raw.trim_start();
    let guarded = if trimmed_start
        .chars()
        .next()
        .is_some_and(|c| matches!(c, '=' | '+' | '-' | '@' | '\t' | '\r'))
    {
        format!("'{raw}")
    } else {
        raw.to_string()
    };
    if guarded.contains([',', '"', '\n', '\r']) {
        format!("\"{}\"", guarded.replace('"', "\"\""))
    } else {
        guarded
    }
}

/// 根据支部名称与已有花名册编号推算下一个唯一编号（优先沿用现有支部缩写前缀，与前端 member-code.ts 对齐）
pub fn generate_next_member_code(branch_name: &str, members: &[Value]) -> String {
    // 1. 优先复用现有花名册中最常见的英文大写前缀（如 ZGSB / JSJ）
    let mut prefix_counts: std::collections::HashMap<String, usize> = std::collections::HashMap::new();
    for m in members {
        if let Some(code) = m.get("code").and_then(|v| v.as_str()).map(str::trim) {
            let p: String = code.chars().take_while(|c| c.is_ascii_alphabetic()).collect();
            let rest = &code[p.len()..];
            if p.len() >= 2 && p.len() <= 6 && !rest.is_empty() && rest.bytes().all(|b| b.is_ascii_digit()) {
                *prefix_counts.entry(p.to_ascii_uppercase()).or_insert(0) += 1;
            }
        }
    }
    let prefix = prefix_counts
        .into_iter()
        .max_by_key(|(_, cnt)| *cnt)
        .map(|(p, _)| p)
        .unwrap_or_else(|| derive_branch_abbr(branch_name));

    let mut max_seq: u32 = 0;
    for m in members {
        if let Some(code) = m.get("code").and_then(|v| v.as_str()).map(str::trim) {
            let upper = code.to_ascii_uppercase();
            if let Some(num_part) = upper.strip_prefix(&prefix) {
                if let Ok(n) = num_part.parse::<u32>() {
                    max_seq = max_seq.max(n);
                }
            }
        }
    }
    format!("{prefix}{:03}", max_seq.saturating_add(1))
}

fn derive_branch_abbr(branch_name: &str) -> String {
    let mut letters = String::new();
    for ch in branch_name.chars() {
        if ch.is_ascii_alphanumeric() {
            letters.push(ch.to_ascii_uppercase());
        } else {
            let init = match ch {
                '智' | '知' | '中' | '支' | '自' | '建' => Some('Z'),
                '感' | '工' | '管' => Some('G'),
                '视' | '算' | '硕' | '生' | '数' | '师' | '实' | '三' | '四' | '十' => Some('S'),
                '觉' | '计' | '究' | '经' => Some('J'),
                '博' | '本' | '部' | '八' => Some('B'),
                '研' | '院' | '医' | '源' | '一' => Some('Y'),
                '科' | '可' => Some('K'),
                '学' | '信' | '械' => Some('X'),
                '软' | '人' => Some('R'),
                '程' | '材' => Some('C'),
                '网' | '物' | '文' | '五' => Some('W'),
                '络' | '联' | '理' | '料' | '六' => Some('L'),
                '安' => Some('A'),
                '全' | '七' => Some('Q'),
                '能' => Some('N'),
                '动' | '电' | '第' | '党' => Some('D'),
                '化' | '环' => Some('H'),
                '通' | '土' => Some('T'),
                '法' => Some('F'),
                '木' => Some('M'),
                '二' => Some('E'),
                _ => None,
            };
            if let Some(c) = init {
                letters.push(c);
            }
        }
        if letters.len() >= 4 {
            break;
        }
    }
    if letters.len() >= 2 { letters } else { "DZB".to_string() }
}

pub fn resolve_archive_paths(
    date_str: Option<&str>,
    cfg: Option<&Value>,
    task_subfolder: Option<&str>,
) -> (String, String, String) {
    let today = chrono::Local::now().date_naive();
    let d = date_str
        .and_then(|s| NaiveDate::parse_from_str(s.trim(), "%Y-%m-%d").ok())
        .unwrap_or(today);
    let y = d.year();
    let m = d.month();

    let scheme = cfg
        .and_then(|c| c.get("scheme"))
        .and_then(|v| v.as_str())
        .unwrap_or("semester");
    let spring_start = (cfg
        .and_then(|c| c.get("springStartMonth"))
        .and_then(|v| v.as_u64())
        .unwrap_or(2) as u32)
        .clamp(1, 6);
    let spring_end = (cfg
        .and_then(|c| c.get("springEndMonth"))
        .and_then(|v| v.as_u64())
        .unwrap_or(7) as u32)
        .clamp(spring_start, 11);
    let period_pattern = cfg
        .and_then(|c| c.get("periodPattern"))
        .and_then(|v| v.as_str())
        .filter(|s| !s.trim().is_empty())
        .unwrap_or(if scheme == "year" { "{year}年度" } else { "{year}年{term}学期" });
    let month_pattern = cfg
        .and_then(|c| c.get("monthPattern"))
        .and_then(|v| v.as_str())
        .filter(|s| !s.trim().is_empty())
        .unwrap_or("{year}年{monthPad}月工作");

    let period_dir = if scheme == "year" {
        let s = period_pattern
            .replace("{year}", &y.to_string())
            .replace("{nextYear}", &(y + 1).to_string())
            .replace("{term}", "全");
        let clean = sanitize_archive_segment(&s);
        if clean.is_empty() { format!("{y}年度") } else { clean }
    } else {
        let is_spring = m >= spring_start && m <= spring_end;
        let term_year = if !is_spring && m < spring_start { y - 1 } else { y };
        let term = if is_spring { "春季" } else { "秋季" };
        let s = period_pattern
            .replace("{year}", &term_year.to_string())
            .replace("{nextYear}", &(term_year + 1).to_string())
            .replace("{term}", term);
        let clean = sanitize_archive_segment(&s);
        if clean.is_empty() { format!("{term_year}年{term}学期") } else { clean }
    };

    let month_pad = format!("{m:02}");
    let month_raw = month_pattern
        .replace("{year}", &y.to_string())
        .replace("{month}", &m.to_string())
        .replace("{monthPad}", &month_pad);
    let month_dir = {
        let clean = sanitize_archive_segment(&month_raw);
        if clean.is_empty() { format!("{y}年{month_pad}月工作") } else { clean }
    };

    let sub = task_subfolder
        .map(sanitize_archive_segment)
        .filter(|s| !s.is_empty());

    let full = match sub {
        Some(sf) => format!("{period_dir}/{month_dir}/{sf}"),
        None => format!("{period_dir}/{month_dir}"),
    };
    (period_dir, month_dir, full)
}

pub fn resolve_semester_month_dirs(date_str: Option<&str>, cfg: Option<&Value>) -> (String, Vec<String>) {
    let today = chrono::Local::now().date_naive();
    let d = date_str
        .and_then(|s| NaiveDate::parse_from_str(s.trim(), "%Y-%m-%d").ok())
        .unwrap_or(today);
    let y = d.year();
    let m = d.month();
    let scheme = cfg
        .and_then(|c| c.get("scheme"))
        .and_then(|v| v.as_str())
        .unwrap_or("semester");
    let spring_start = (cfg
        .and_then(|c| c.get("springStartMonth"))
        .and_then(|v| v.as_u64())
        .unwrap_or(2) as u32)
        .clamp(1, 6);
    let spring_end = (cfg
        .and_then(|c| c.get("springEndMonth"))
        .and_then(|v| v.as_u64())
        .unwrap_or(7) as u32)
        .clamp(spring_start, 11);

    let (period_dir, _, _) = resolve_archive_paths(Some(&d.format("%Y-%m-%d").to_string()), cfg, None);
    let mut month_dirs = Vec::new();
    if scheme == "year" {
        for cur in 1..=12 {
            let sample = format!("{y}-{cur:02}-01");
            let (_, mdir, _) = resolve_archive_paths(Some(&sample), cfg, None);
            month_dirs.push(format!("{period_dir}/{mdir}"));
        }
        return (period_dir, month_dirs);
    }
    let is_spring = m >= spring_start && m <= spring_end;
    if is_spring {
        for cur in spring_start..=spring_end {
            let sample = format!("{y}-{cur:02}-01");
            let (_, mdir, _) = resolve_archive_paths(Some(&sample), cfg, None);
            month_dirs.push(format!("{period_dir}/{mdir}"));
        }
    } else {
        let base_year = if m < spring_start { y - 1 } else { y };
        for cur in (spring_end + 1)..=12 {
            let sample = format!("{base_year}-{cur:02}-01");
            let (_, mdir, _) = resolve_archive_paths(Some(&sample), cfg, None);
            month_dirs.push(format!("{period_dir}/{mdir}"));
        }
        for cur in 1..spring_start {
            let sample = format!("{}-{cur:02}-01", base_year + 1);
            let (_, mdir, _) = resolve_archive_paths(Some(&sample), cfg, None);
            month_dirs.push(format!("{period_dir}/{mdir}"));
        }
    }
    (period_dir, month_dirs)
}
