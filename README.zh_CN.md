# Qubit Progress

[![Rust CI](https://github.com/qubit-ltd/rs-progress/actions/workflows/ci.yml/badge.svg)](https://github.com/qubit-ltd/rs-progress/actions/workflows/ci.yml)
[![Coverage](https://img.shields.io/endpoint?url=https://qubit-ltd.github.io/rs-progress/coverage-badge.json)](https://qubit-ltd.github.io/rs-progress/coverage/)
[![Crates.io](https://img.shields.io/crates/v/qubit-progress.svg?color=blue)](https://crates.io/crates/qubit-progress)
[![Rust](https://img.shields.io/badge/rust-1.100.1+-blue.svg?logo=rust)](https://www.rust-lang.org)
[![License](https://img.shields.io/badge/license-Apache%202.0-blue.svg)](LICENSE)
[![English Document](https://img.shields.io/badge/Document-English-blue.svg)](README.md)

`qubit-progress` 是一个面向单次长耗时操作、具有生命周期安全保证的进度上报库。它向上报器（`Reporter`）发送完整且不可变的事件：每个事件都包含操作阶段、耗时、稳定的指标元数据和最新动态计数。

## 这个库解决什么问题？

进度上报常被绑死在终端进度条上，或以零散计数器散落在复制循环中。这样既难以把同一状态同时发送给日志、JSON、UI 或遥测系统，也会迫使消费者根据增量重建状态。进入多线程后，操作所有者和更新计数的工作线程又常常不是同一段代码。

本库把这两类状态分开：启动时仅配置一次 `Metric` 的稳定 ID、显示名称和可选总量；随后由 `Progress` 持有动态计数，可克隆的指标句柄以经过校验的生命周期转换更新它们，每个事件都读取一个内部一致的快照。需要一次原子改变多个生命周期计数时使用 `MetricDelta`，需要关联业务上下文时使用会附加到每个事件的 `OperationAttributes`。包含多个指标时，只保证每个指标快照各自一致；运行中的多个指标之间不是全局原子视图。终态方法会消费 `Progress`，因此在安全 Rust 中至多发送一个终态事件，且不能在终态后继续上报；`finish()` 要求 active 为零且已知总量全部完成；如果业务明确允许未完成状态成功结束，可使用 `finish_unchecked()`。但若在调用终态方法前丢弃对象或发生 unwind，操作仍可能没有终态事件。

事件投递采用“最多一次”语义：库会把上报器错误返回给调用方，不会自动重试。
如果业务层选择重试，必须考虑上报器可能已经接受事件、但随后仍返回错误，
因此重试可能造成重复事件；需要幂等的上报器应使用应用生成的进程实例 ID 作为命名空间，
并按 `(process_instance_id, operation_id, sequence)` 去重。实例 ID 可放入
`OperationAttributes` 或外部信封；并发实例与进程重启后应使用新值。只有任务 ID 和
attempt 足以唯一标识进程及进度实例时，才能用它们代替实例 ID。重放投递错误返回的原始
Event 会保留原键；重新调用 `report()` 或重新启动会创建不同事件，进程重启后 operation ID
还可能重复，因此这些调用都不能自动视作原事件重放。

## 安装

```toml
[dependencies]
qubit-progress = "0.10"
```

需要序列化或反序列化事件数据时开启 `serde`；需要 `JsonLinesReporter` 时开启
`json-lines`（它会同时开启 `serde`）；需要 `LogReporter` 时开启 `log`。

## 常规用法：复制一组文件

假设导入命令要复制一组已知文件。操作只在启动时声明文件总数；每复制一个文件前将其标为进行中，成功后再标为成功并上报最新计数。`TextReporter` 将每个事件写成一行到标准错误；替换上报器后，同一段 `Progress` 代码也可以服务于其他输出目标。

```rust
use std::{fs, io};
use qubit_progress::{Metric, Progress, TextReporter};

fn copy_files(files: &[(&str, &str)]) -> Result<(), Box<dyn std::error::Error>> {
    let reporter = TextReporter::new(io::stderr());
    let mut progress = Progress::builder(&reporter)
        .attribute("job_id", "import-42")
        .metric(Metric::new("files", "文件").total(files.len() as u64))
        .start()?;

    let copy_result = (|| -> Result<(), Box<dyn std::error::Error>> {
        let files_metric = progress.metric("files").expect("configured metric must exist");
        for (source, destination) in files {
            files_metric.start(1)?;
            fs::copy(source, destination)?;
            files_metric.succeed(1)?;
            progress.report()?;
        }
        Ok(())
    })();

    match copy_result {
        Ok(()) => {
            progress.finish()?;
            Ok(())
        }
        Err(error) => {
            if let Err(report_error) = progress.fail() {
                eprintln!("terminal reporting also failed: {report_error}");
            }
            Err(error)
        }
    }
}
```

`Started`、每个 `Running` 和 `Succeeded` 事件都会携带已配置的总量。业务代码无需重复填写固定配置，上报器也不需要之前的事件即可理解当前状态。

这个示例展示了成功和失败路径；它保留原始业务错误，并单独记录终态上报错误。取消时，
应在返回前发送对应终态事件；具体模式见
[结束每次操作](doc/user_guide.zh_CN.md#结束每次操作)。

## 工作线程场景：自动上报共享的复制状态

对于并行或由工作线程驱动的任务，可让 `Progress` 在整个操作期间只拥有一个有作用域的后台上报线程。所有工作线程共享可克隆的指标句柄和 `ProgressNotifier`，由这个线程合并通知并发送事件。自动上报器会独占借用 `Progress`，且借用持续到整个 `thread::scope` 结束。`stop()` 会同步停止并回收后台线程，但不能提前结束该借用。应在 scope 返回后再手工上报、修改阶段或结束操作；需要在外层工作中继续操作时，可用内层 scope 包住自动上报阶段。

```rust
use std::{thread, time::Duration};
use qubit_progress::{Metric, Progress, TextReporter};

let reporter = TextReporter::new(std::io::stderr());
let mut progress = Progress::builder(&reporter)
    .interval(Duration::from_secs(1))
    .metric(Metric::new("files", "文件").total(2))
    .start()?;
let files_metric = progress.metric("files").expect("configured metric must exist");

thread::scope(|scope| -> Result<(), qubit_progress::AutoReporterError> {
    let auto = progress.spawn_auto_reporter(scope);

    let worker = scope.spawn(move || {
        // 此工作线程将两个文件作为一批复制，因此每次状态转换都更新两个文件。
        files_metric.start(2).expect("metric update must succeed");
        // 在这里复制这两个文件。
        files_metric.succeed(2).expect("metric update must succeed");
    });
    worker.join().expect("copy worker panicked");
    auto.stop()?;
    Ok(())
})?;

progress.finish()?;
# Ok::<(), Box<dyn std::error::Error>>(())
```

未调用 `.interval(...)` 时，默认间隔是 `Duration::ZERO`：工作线程在状态变化后调用 `notify()`，重复通知会合并为至多一个待发送上报。本示例设置了正间隔，因此后台上报器会改为周期性发送心跳；`notify()` 是无操作，工作线程无需承担通知同步开销。后台上报器只会因定时器或 `stop()` 被唤醒。相对时间调度接受包括 `Duration::MAX` 在内的所有间隔；该值只是不再产生未来的自动到期点。

## 下一步

请阅读[用户指南](doc/user_guide.zh_CN.md)，了解生命周期模型、校验规则、调度、自动上报、上报器与错误处理；API 细节见 [docs.rs](https://docs.rs/qubit-progress)。

## 测试

```bash
# 使用默认 feature 集运行测试
cargo test

# 使用项目声明的全部 feature 运行测试
cargo test --all-features

# 运行项目 CI 检查
./.infra/bin/ci-check.sh

# 检查代码覆盖率
./.infra/bin/coverage.sh
```

## 许可证

Copyright (c) 2025 - 2026. Haixing Hu. All rights reserved.

本项目基于 Apache License 2.0 授权。完整许可证文本请参阅
[LICENSE](LICENSE)。

## 贡献

欢迎贡献。请遵循 Rust API 指南，及时更新公共 API 文档与测试，并在提交
Pull Request 前运行 `./.infra/bin/align-ci.sh`格式化代码，运行`./.infra/bin/ci-check.sh`对齐CI要求。

## 作者

**Haixing Hu** - *Qubit Co. Ltd.*

仓库地址：[https://github.com/qubit-ltd/rs-progress](https://github.com/qubit-ltd/rs-progress)
